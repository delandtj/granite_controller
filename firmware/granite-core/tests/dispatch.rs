//! The dispatcher of ADR 0004 decision 6: every transport funnels
//! through it, it checks the target, submits a plane job and answers
//! `accepted`.
//!
//! The job itself never reaches a plane here - there is no link in this
//! test - so the plane client finishes it as `absent` straight away.
//! What this file pins down is the vocabulary, the target checks and the
//! bookkeeping; the end-to-end path (command, plane job, ack) runs in
//! granite-sim against the fake planes.

use granite_core::config::Config;
use granite_core::dispatch::{DispatchCtx, Dispatched, SideEffect, dispatch};
use granite_core::jobs::{JobLog, MAX_PENDING};
use granite_core::modbus_map::{cmd_word, command_from_coil, command_from_holding};
use granite_core::msg::{Args, Code, Command, CommandKind, Outcome, Reply};
use granite_core::node::{Escalation, NodeSettings};
use granite_core::observed::{NodeObs, Observed, PlaneObs, UnitObs};
use granite_core::plane::model::{HostState, PowerState};
use granite_core::plane::{Plane, PlaneClient, UpdatePolicy};
use granite_core::rules::RuleEngine;
use granite_core::{NodeId, Target};

/// A controller with one plane on it, as the snapshot sees it.
struct Harness {
    observed: Observed,
    plane: PlaneClient,
    jobs: JobLog,
    rules: RuleEngine,
    config: Config,
    /// What the platform layer has staged, as the dispatcher sees it.
    staged: Vec<granite_core::config::Section>,
    now_ms: u64,
}

impl Harness {
    fn new() -> Self {
        let mut h = Harness {
            observed: Observed::new(),
            plane: PlaneClient::new(1),
            jobs: JobLog::new(),
            rules: RuleEngine::with_rules(Config::default().rules.rules),
            config: Config::default(),
            staged: Vec::new(),
            now_ms: 1_000,
        };
        h.add_plane(0);
        h.add_node(1, true);
        h.add_node(2, true);
        h
    }

    /// A plane that answers, with unit 0 on the chain.
    fn add_plane(&mut self, number: u8) {
        let mut plane = PlaneObs::of_plane(&Plane::new(0x30 + number));
        plane.info_ms = 10;
        plane.ts_ms = 20;
        plane.units_present = 0b0001;
        plane.units = (0..4)
            .map(|unit| UnitObs {
                unit,
                present: unit == 0,
                ..UnitObs::default()
            })
            .collect();
        self.observed.planes.push(plane);
    }

    /// A node with a module in its slot.
    fn add_node(&mut self, node: NodeId, present: bool) {
        let power = if present {
            PowerState::On
        } else {
            PowerState::Absent
        };
        self.add_node_in(node, present, power, HostState::On);
    }

    /// A present node whose rail is down and whose host is dark: what
    /// `on_all` is for.
    fn add_dark_node(&mut self, node: NodeId) {
        self.add_node_in(node, true, PowerState::Off, HostState::Unknown);
    }

    fn add_node_in(&mut self, node: NodeId, present: bool, power: PowerState, host: HostState) {
        let (address, slot) = granite_core::plane::node_location(node).expect("a node id");
        let mut obs = NodeObs::unknown(node, address, slot);
        obs.present = present;
        obs.power = power;
        obs.host = host;
        obs.ts_ms = 20;
        self.observed.nodes.push(obs);
        self.observed.nodes.sort_by_key(|n| n.node);
    }

    fn run(&mut self, cmd: &Command) -> (Reply, Vec<SideEffect>) {
        let out = self.dispatched(cmd);
        (out.reply, out.effects)
    }

    fn dispatched(&mut self, cmd: &Command) -> Dispatched {
        let out = self.dispatched_raw(cmd);
        // Every reply this file produces holds ADR 0009's invariants:
        // `ok` is the outcome, and a latch belongs to one code.
        assert_eq!(
            out.reply.ok,
            matches!(out.reply.outcome, Outcome::Accepted | Outcome::Done),
            "ok disagrees with the outcome: {:?}",
            out.reply
        );
        assert_eq!(
            out.reply.latch.is_some(),
            out.reply.code == Some(Code::Latched),
            "a latch belongs to the `latched` code: {:?}",
            out.reply
        );
        out
    }

    fn dispatched_raw(&mut self, cmd: &Command) -> Dispatched {
        let mut ctx = DispatchCtx {
            now_ms: self.now_ms,
            device_id: "granite-test",
            observed: &self.observed,
            plane: &mut self.plane,
            jobs: &mut self.jobs,
            rules: &mut self.rules,
            config: &mut self.config,
            staged: &self.staged,
            verify_sig: None,
        };
        dispatch(cmd, &mut ctx)
    }

    fn verb(&mut self, action: CommandKind, target: Target) -> Reply {
        let cmd = Command::new("c-1", action).with_target(target);
        self.run(&cmd).0
    }
}

#[test]
fn a_node_verb_becomes_a_plane_job_and_answers_accepted() {
    let mut h = Harness::new();
    for action in [
        CommandKind::On,
        CommandKind::Off,
        CommandKind::ForceOff,
        CommandKind::Reset,
        CommandKind::Cycle,
        CommandKind::Press,
        CommandKind::PowerOn,
        CommandKind::PowerOff,
        CommandKind::ClearLatch,
    ] {
        let reply = h.verb(action, Target::Node(1));
        assert!(reply.ok, "{action} was refused: {:?}", reply.error);
        assert_eq!(reply.result.as_deref(), Some("accepted"), "{action}");
        assert!(reply.job.is_some(), "{action} carries its job id");
    }
    // on_all is a group and takes every present node that is not
    // already running: nodes 1 and 2 are up, node 3 is dark.
    h.add_dark_node(3);
    let reply = h.verb(CommandKind::OnAll, Target::All);
    assert!(reply.ok);
    assert!(reply.job.is_some());
}

#[test]
fn the_plane_and_unit_verbs_need_their_own_targets() {
    let mut h = Harness::new();
    let reboot = h.verb(CommandKind::PlaneReboot, Target::Plane(0));
    assert!(reboot.ok, "{:?}", reboot.error);

    let unit = h.verb(CommandKind::UnitReset, Target::Unit { plane: 0, unit: 0 });
    assert!(unit.ok, "{:?}", unit.error);

    // Unit 1 is not on the chain.
    let absent = h.verb(CommandKind::UnitReset, Target::Unit { plane: 0, unit: 1 });
    assert!(!absent.ok);
    assert!(absent.error.unwrap().contains("not present"));

    // A node verb with a plane target is a refusal, not a guess.
    let wrong = h.verb(CommandKind::On, Target::Plane(0));
    assert!(!wrong.ok);
    assert!(wrong.error.unwrap().contains("single node target"));

    // And `all` under a board verb names no board.
    let board = h.verb(CommandKind::UnitReset, Target::All);
    assert!(!board.ok);
    assert!(board.error.unwrap().contains("needs a unit target"));

    // And a plane verb for a plane that does not answer.
    let gone = h.verb(CommandKind::PlaneReboot, Target::Plane(3));
    assert!(!gone.ok);
}

#[test]
fn an_absent_node_fails_at_once() {
    let mut h = Harness::new();
    h.add_node(5, false);

    let absent = h.verb(CommandKind::On, Target::Node(5));
    assert!(!absent.ok, "a node whose slot is empty is refused");
    assert!(absent.job.is_none(), "nothing was submitted");
    // The refusal is typed as well as worded (ADR 0009 component 2).
    assert_eq!(absent.outcome, Outcome::Refused);
    assert_eq!(absent.code, Some(Code::NotPresent));

    // Node 9 is on plane 1, which does not answer at all.
    let no_plane = h.verb(CommandKind::On, Target::Node(9));
    assert!(!no_plane.ok);
    assert_eq!(no_plane.code, Some(Code::PlaneNotPresent));
    assert!(no_plane.error.unwrap().contains("plane 1"));

    // A node id that is not one.
    let nonsense = h.verb(CommandKind::On, Target::Node(200));
    assert!(!nonsense.ok);
    assert_eq!(nonsense.code, Some(Code::BadTarget));
}

/// A plane moved to another address leaves its old node ids in the
/// intended-off set. A rail-on verb for such an id cannot reach a
/// plane, but it takes the id out of the set and says so; every other
/// verb, and a rail-on verb for an id not in the set, is still refused.
#[test]
fn a_rail_on_verb_clears_an_absent_node_from_the_intended_off_set() {
    let mut h = Harness::new();
    // Nodes 58 and 59 are on plane 7, which does not answer.
    h.plane.load_intended_off(&[58, 59]);
    let _ = h.plane.take_intent_dirty();

    let off = h.verb(CommandKind::PowerOff, Target::Node(58));
    assert!(!off.ok, "a rail-off verb is refused as before");
    assert_eq!(h.plane.intended_off(), &[58, 59]);

    let cleared = h.verb(CommandKind::PowerOn, Target::Node(58));
    assert!(cleared.ok, "{:?}", cleared.error);
    assert_eq!(cleared.result.as_deref(), Some("cleared"));
    assert_eq!(cleared.outcome, Outcome::Done);
    assert_eq!(cleared.code, Some(Code::IntentCleared));
    assert!(cleared.job.is_none(), "nothing goes to a plane");
    assert_eq!(h.plane.intended_off(), &[59]);
    assert!(h.plane.take_intent_dirty(), "the firmware stores the change");

    let again = h.verb(CommandKind::PowerOn, Target::Node(58));
    assert!(!again.ok, "not in the set any more: the usual refusal");
    assert!(again.error.unwrap().contains("plane 7"));

    let on = h.verb(CommandKind::On, Target::Node(59));
    assert!(on.ok, "{:?}", on.error);
    assert!(h.plane.intended_off().is_empty());
}

#[test]
fn a_job_is_remembered_so_the_ack_finds_its_command() {
    let mut h = Harness::new();
    let reply = h.verb(CommandKind::Off, Target::Node(2));
    let job = reply.job.expect("a job id");
    // The client has no link, so it finished the job as absent at once;
    // the log still knows whose job it was until the firmware drains it.
    let pending = h.jobs.pending(job).expect("the job is in the log");
    assert_eq!(pending.command_id, "c-1");
    assert_eq!(pending.verb, CommandKind::Off);
    assert_eq!(pending.nodes, vec![2]);
    assert_eq!(h.jobs.job_of("c-1"), Some(job));

    let finished = h.plane.drain_jobs();
    assert_eq!(finished.len(), 1, "the job ended without a plane");
    let done = h.jobs.finish(&finished[0], h.now_ms + 10);
    let ack = done.reply.expect("the command is finished");
    assert_eq!(ack.id, "c-1");
    assert!(!ack.ok, "an absent plane is not a success");
    assert!(h.jobs.last(2).and_then(|l| l.result.clone()).is_some());
}

/// A command that is running is never dropped to make room: its ack
/// would never come. When there is no room the next one is told so,
/// before anything of it goes to a plane.
#[test]
fn a_full_table_refuses_and_forgets_nobody() {
    let mut h = Harness::new();
    for i in 0..MAX_PENDING {
        let cmd = Command::new(format!("c-{i}"), CommandKind::Off).with_target(Target::Node(2));
        assert!(h.dispatched(&cmd).reply.ok, "command {i}");
    }
    let submitted = h.plane.drain_jobs();
    assert_eq!(submitted.len(), MAX_PENDING);

    let one_more = Command::new("c-more", CommandKind::Off).with_target(Target::Node(1));
    let reply = h.dispatched(&one_more).reply;
    assert_eq!(
        (reply.outcome, reply.code),
        (Outcome::Refused, Some(Code::Busy)),
        "{reply:?}"
    );
    assert!(h.plane.drain_jobs().is_empty(), "nothing was submitted");
    assert!(h.jobs.job_of("c-0").is_some(), "the oldest still waits");

    // One of them ends, and there is room again.
    let done = h.jobs.finish(&submitted[0], h.now_ms + 10);
    assert_eq!(done.reply.expect("its ack").id, "c-0");
    assert!(h.dispatched(&one_more).reply.ok);
}

/// Bug: only `on_all` accepted target `all`, so the default rules 1 and
/// 2 (`force_off` on `all`) switched nothing off. Every node verb now
/// fans out over every present node, one plane job each.
#[test]
fn all_fans_a_node_verb_out_over_every_present_node() {
    let mut h = Harness::new();
    h.add_plane(1);
    h.add_node(9, true);
    h.add_node(10, false); // present=false: not in the set
    let present = vec![1, 2, 9];

    for action in [
        CommandKind::On,
        CommandKind::Off,
        CommandKind::ForceOff,
        CommandKind::Reset,
        CommandKind::Cycle,
        CommandKind::Press,
        CommandKind::PowerOn,
        CommandKind::PowerOff,
        CommandKind::ClearLatch,
    ] {
        let out = h.dispatched(&Command::new("c-all", action).with_target(Target::All));
        assert!(out.reply.ok, "{action} on all: {:?}", out.reply.error);
        assert_eq!(out.reply.result.as_deref(), Some("accepted"), "{action}");
        assert_eq!(
            out.jobs.len(),
            present.len(),
            "{action} is one job per present node"
        );
        assert_eq!(out.reply.job, out.jobs.first().copied());
        // One log entry for the whole command, over all three nodes.
        let entry = h
            .jobs
            .pending(out.jobs[2])
            .expect("every job finds the command");
        assert_eq!(entry.command_id, "c-all");
        assert_eq!(entry.target, Target::All);
        assert_eq!(entry.nodes, present);
        h.plane.drain_jobs();
    }

    // on_all stays one group job.
    h.add_dark_node(11);
    let group = h.dispatched(&Command::new("c-group", CommandKind::OnAll).with_target(Target::All));
    assert_eq!(group.jobs.len(), 1, "on_all is one staggered group");
}

/// The group is acked once, when its last job has reported.
#[test]
fn a_fan_out_is_acked_once() {
    let mut h = Harness::new();
    let out = h.dispatched(&Command::new("c-all", CommandKind::ForceOff).with_target(Target::All));
    assert_eq!(out.jobs.len(), 2);

    let finished = h.plane.drain_jobs();
    assert_eq!(finished.len(), 2, "no plane answers: both end at once");
    let first = h.jobs.finish(&finished[0], h.now_ms + 10);
    assert!(
        first.reply.is_none(),
        "the ack waits for the rest of the group"
    );
    let last = h.jobs.finish(&finished[1], h.now_ms + 20);
    let ack = last.reply.expect("the group is finished");
    assert_eq!(ack.id, "c-all");
    assert_eq!(ack.job, out.reply.job);
    assert!(!ack.ok);
    assert_eq!(ack.error.as_deref(), Some("2 of 2 failed: absent"));
    // Both nodes carry their own result.
    for node in [1, 2] {
        assert!(h.jobs.last(node).and_then(|l| l.result.clone()).is_some());
    }
}

/// Bug: `on_all` cut the rail of every present node, running ones
/// included, and staggered them back on. ADR 0004 decision 4 calls it a
/// staggered `on`: a running node is left alone, and only a node whose
/// rail is down is named to the plane's stagger.
#[test]
fn on_all_leaves_the_nodes_that_run_alone() {
    use granite_core::plane::{Command as PlaneJob, NodeCommand};

    let mut h = Harness::new();
    // Nodes 1 and 2 run (rail and host on). Node 3's rail is up but its
    // host is dark, node 4 is off altogether.
    h.add_dark_node(4);
    h.add_node_in(3, true, PowerState::On, HostState::Off);

    let out = h.dispatched(&Command::new("c-on-all", CommandKind::OnAll).with_target(Target::All));
    assert!(out.reply.ok, "{:?}", out.reply.error);
    assert_eq!(out.jobs.len(), 1, "one staggered group");
    // The client has no link, so the job is already finished and
    // carries the command the dispatcher built.
    let finished = h.plane.drain_jobs();
    match &finished[0].command {
        PlaneJob::Node(NodeCommand::OnAll { nodes, stagger, .. }) => {
            assert_eq!(nodes, &vec![3, 4], "the running nodes are left out");
            assert_eq!(stagger, &vec![4], "only a rail that is down is cut");
        }
        other => panic!("expected on_all, got {other:?}"),
    }

    // Every present node running: nothing to ask a plane for.
    let mut all_up = Harness::new();
    let out = all_up.dispatched(&Command::new("c-idle", CommandKind::OnAll).with_target(Target::All));
    assert!(out.reply.ok, "{:?}", out.reply.error);
    assert_eq!(out.reply.result.as_deref(), Some("done"));
    assert!(out.jobs.is_empty(), "no node was touched");
}

/// Bug: the MQTT ack gave up after a fixed 300 s and the plane job
/// after 600 s, while a node's `t_soft_off_s` may be 3600. The
/// deadlines are derived from the command and the node's settings now.
#[test]
fn the_ack_and_job_timeouts_cover_the_longest_sequence() {
    use granite_core::dispatch::{ACK_GRACE_MS, ack_timeout_ms};
    use granite_core::plane::{JOB_MARGIN_MS, NodeCommand, job_timeout_ms};

    let mut cfg = Config::default();
    // A node that waits an hour for its host before escalating.
    cfg.nodes.nodes.push(NodeSettings {
        node: 1,
        t_soft_off_s: granite_core::node::MAX_SOFT_OFF_S,
        ..NodeSettings::for_node(1)
    });

    let hour_ms = u64::from(granite_core::node::MAX_SOFT_OFF_S) * 1_000;
    let off = Command::new("c-off", CommandKind::Off).with_target(Target::Node(1));
    let ack = ack_timeout_ms(&off, &cfg.nodes);
    assert!(
        ack > hour_ms + JOB_MARGIN_MS,
        "an ack has to outlast the sequence and the client's margin: {ack} ms"
    );

    // The job's own deadline is shorter than the ack's, so the client's
    // `timed_out` outcome wins the race and the ack says what happened.
    let job = job_timeout_ms(&granite_core::plane::Command::Node(
        NodeCommand::off(1).with_opts(granite_core::plane::NodeOptions::of_settings(
            &cfg.nodes.settings(1),
        )),
    ));
    assert!(job > hour_ms, "the job covers the whole soft-off window");
    assert_eq!(ack, job + ACK_GRACE_MS);

    // The default node keeps the ack short: 120 s soft off, not an hour.
    let default_off = Command::new("c-off2", CommandKind::Off).with_target(Target::Node(2));
    let short = ack_timeout_ms(&default_off, &cfg.nodes);
    assert!(short < ack, "{short} ms for a default node, {ack} for node 1");
    assert!(
        short > u64::from(granite_core::node::DEFAULT_SOFT_OFF_S) * 1_000,
        "but still longer than the window it waits: {short} ms"
    );

    // A press is seconds of work, so it is not given minutes of grace
    // beyond the margins.
    let press = Command::new("c-press", CommandKind::Press).with_target(Target::Node(2));
    let press_ms = ack_timeout_ms(&press, &cfg.nodes);
    assert!(press_ms < short, "a press is quicker than a soft off");

    // `all` takes the slowest node of the set, so the group is covered.
    let all_off = Command::new("c-all", CommandKind::Off).with_target(Target::All);
    assert_eq!(
        ack_timeout_ms(&all_off, &cfg.nodes),
        ack,
        "the group waits as long as its slowest member"
    );
}

/// With no plane at all there is nothing to fan out to.
#[test]
fn all_with_no_present_node_is_refused() {
    let mut h = Harness::new();
    h.observed.nodes.clear();
    let reply = h.verb(CommandKind::ForceOff, Target::All);
    assert!(!reply.ok);
    assert_eq!(reply.error.as_deref(), Some("no node is present"));
    assert_eq!(reply.code, Some(Code::NonePresent));
}

#[test]
fn the_node_settings_shape_the_verb() {
    let mut h = Harness::new();
    h.config.nodes.nodes.push(NodeSettings {
        node: 1,
        led_sense: false,
        t_soft_off_s: 30,
        escalation: Escalation::None,
        ..NodeSettings::for_node(1)
    });
    // Nothing is observable from here but the acceptance: what the
    // settings produce on the wire is checked in granite-core's command
    // tests and end to end in granite-sim.
    let reply = h.verb(CommandKind::Off, Target::Node(1));
    assert!(reply.ok);
    assert_eq!(h.config.nodes.settings(1).t_soft_off_s, 30);
    assert_eq!(h.config.nodes.settings(1).escalation, Escalation::None);
    assert!(!h.config.nodes.settings(1).led_sense);
    // A node with no entry of its own gets the defaults.
    assert_eq!(
        h.config.nodes.settings(7).escalation,
        Escalation::HoldThenCut
    );
    assert_eq!(h.config.nodes.name_of(7), "node7");
}

/// ADR 0004, "`force_off` always ends with the rail down": the verb the
/// safety rules fire carries its cut stage through the dispatcher, with
/// `force` set and whatever the arguments say about escalation.
#[test]
fn the_safety_force_off_keeps_its_cut_stage() {
    use granite_core::msg::Args;
    use granite_core::rules::{Fired, Rearm, RuleAction};

    let mut h = Harness::new();

    // What `rules.rs` builds for a leak or an over-temperature rule.
    let fired = Fired {
        rule_id: 4,
        name: "leak float closed".into(),
        action: RuleAction::Act {
            kind: CommandKind::ForceOff,
        },
        target: Target::Node(1),
        value: Some(1),
        rearm: Rearm::Auto,
        retry: false,
    };
    let command = fired.command().expect("an acting rule has a command");
    assert!(command.args.force, "the safety action carries force");
    assert_eq!(command.action, CommandKind::ForceOff);

    let out = h.dispatched(&command);
    assert!(out.reply.ok, "{:?}", out.reply.error);
    assert_eq!(out.jobs.len(), 1, "one plane job for the node it names");

    // The verb the dispatcher builds from those arguments keeps its cut
    // stage. `no_escalate` takes the plane's own escalation away; the
    // controller's cut stays, because that is what `force_off`
    // promises, while `off` under the same argument has none.
    let opts = Args {
        no_escalate: true,
        force: true,
        ..Args::default()
    }
    .apply_to(granite_core::plane::NodeOptions::of_settings(
        &h.config.nodes.settings(1),
    ));
    let force = granite_core::plane::NodeCommand::force_off(1).with_opts(opts);
    assert_eq!(force.stages().len(), 2, "the cut stage is there");
    assert_eq!(
        force.stage_condition(1),
        granite_core::plane::StageCondition::RailStillUp
    );
    assert!(force.intends_rail_off());
    assert_eq!(
        granite_core::plane::NodeCommand::off(1)
            .with_opts(opts)
            .stages()
            .len(),
        1,
        "`off` with no escalation asked for no cut"
    );
}

/// ADR 0004, "Two explicit verbs": both reach the plane, and the hold
/// is refused where there is no front panel.
#[test]
fn the_explicit_force_verbs_dispatch() {
    let mut h = Harness::new();
    for action in [CommandKind::ForceButtonOff, CommandKind::ForcePowerOff] {
        let reply = h.verb(action, Target::Node(1));
        assert!(reply.ok, "{action} was refused: {:?}", reply.error);
        assert_eq!(reply.result.as_deref(), Some("accepted"), "{action}");
    }

    h.config.nodes.nodes.push(NodeSettings {
        front_panel: false,
        ..NodeSettings::for_node(1)
    });
    let reply = h.verb(CommandKind::ForceButtonOff, Target::Node(1));
    assert!(!reply.ok, "the hold reaches nothing on node 1");
    assert_eq!(reply.code, Some(Code::NoFrontPanel));
    assert!(
        reply.error.unwrap_or_default().contains("no front panel"),
        "the reason names the cabling"
    );
    // The rail verb is still fine: it never wanted a button.
    let reply = h.verb(CommandKind::ForcePowerOff, Target::Node(1));
    assert!(reply.ok, "{:?}", reply.error);
}

/// ADR 0004, "Nodes without a front panel": `reset` and `press` are
/// refused at dispatch, the rail verbs are accepted, and a group verb
/// still reaches the nodes it can.
#[test]
fn a_node_without_a_front_panel_refuses_the_button_verbs() {
    let mut h = Harness::new();
    h.config.nodes.nodes.push(NodeSettings {
        front_panel: false,
        ..NodeSettings::for_node(1)
    });

    for action in [CommandKind::Reset, CommandKind::Press] {
        let reply = h.verb(action, Target::Node(1));
        assert!(!reply.ok, "{} must be refused", action.as_str());
        let error = reply.error.unwrap_or_default();
        assert!(error.contains("no front panel"), "{error}");
    }

    // The rail verbs are accepted and become a job.
    for action in [
        CommandKind::On,
        CommandKind::Off,
        CommandKind::ForceOff,
        CommandKind::Cycle,
        CommandKind::PowerOn,
        CommandKind::PowerOff,
    ] {
        let out = h.dispatched(&Command::new("c-v", action).with_target(Target::Node(1)));
        assert!(
            out.reply.ok,
            "{} should be accepted: {:?}",
            action.as_str(),
            out.reply.error
        );
        assert_eq!(out.jobs.len(), 1, "{} became one job", action.as_str());
    }

    // `reset` on `all` still reaches node 2, which has its buttons.
    let out = h.dispatched(&Command::new("c-rst-all", CommandKind::Reset).with_target(Target::All));
    assert!(out.reply.ok, "{:?}", out.reply.error);
    assert_eq!(out.jobs.len(), 1, "one job, for the node that has a panel");

    // With nobody left to press, the group is the refusal.
    h.config.nodes.nodes.push(NodeSettings {
        front_panel: false,
        ..NodeSettings::for_node(2)
    });
    let reply = h.verb(CommandKind::Reset, Target::All);
    assert!(!reply.ok);
    assert!(
        reply.error.unwrap_or_default().contains("no front panel"),
        "the reason is the nodes', not 'no node is present'"
    );
}

#[test]
fn the_non_plane_commands_still_work() {
    let mut h = Harness::new();

    let scan = h.run(&Command::new("c-scan", CommandKind::ProbeScan));
    assert!(scan.0.ok);
    assert_eq!(scan.1, vec![SideEffect::ProbeScan]);

    let reboot = h.run(&Command::new("c-rb", CommandKind::Reboot));
    assert_eq!(reboot.1, vec![SideEffect::Reboot]);

    let bad_factory = h.run(&Command::new("c-fr", CommandKind::FactoryReset));
    assert!(!bad_factory.0.ok);
    let factory = h.run(
        &Command::new("c-fr2", CommandKind::FactoryReset).with_args(Args {
            confirm: Some(String::from("granite-test")),
            ..Args::default()
        }),
    );
    assert_eq!(factory.1, vec![SideEffect::FactoryReset]);

    let get = h.run(&Command::new("c-get", CommandKind::ConfigGet));
    assert!(get.0.ok && get.0.data.is_some());

    let ack = h.run(
        &Command::new("c-ack", CommandKind::RuleAck).with_args(Args {
            rule: Some(1),
            ..Args::default()
        }),
    );
    assert!(ack.0.ok, "rule 1 is one of the defaults");

    let version = Command {
        v: 99,
        ..Command::new("c-v", CommandKind::On)
    };
    assert!(!h.run(&version).0.ok, "an unknown payload version");
}

/// ADR 0004, "Plane log readout" and "As built": `plane_log` names a
/// plane, and the lines in its ack come from a read taken for the
/// command - which the dispatcher cannot do itself, so it builds the
/// payload from the cache, marks it stale and asks the task that owns
/// the link to do the read ([`SideEffect::ReadPlaneLog`]).
#[test]
fn plane_log_names_a_plane_and_answers_with_its_lines() {
    let mut h = Harness::new();

    let reply = h.verb(CommandKind::PlaneLog, Target::Plane(0));
    assert!(reply.ok, "{:?}", reply.error);
    let data = reply.data.expect("the lines");
    assert_eq!(data["plane"], 0);
    assert_eq!(
        data["lines"].as_array().expect("an array").len(),
        0,
        "no plane has answered this client, so its cache is empty"
    );
    assert_eq!(
        data["stale"], true,
        "the dispatcher's own payload is the cache, and says so"
    );

    // A plane the snapshot does not have, and a target that is not a
    // plane at all.
    let absent = h.verb(CommandKind::PlaneLog, Target::Plane(3));
    assert!(!absent.ok);
    assert_eq!(absent.error.as_deref(), Some("plane 3 is not present"));
    // `plane_log` is answered by the dispatcher, not by a plane job, so
    // it reports as the other non-verb commands do: no code
    // (ADR 0009 component 2).
    assert_eq!((absent.outcome, absent.code), (Outcome::Refused, None));
    let not_a_plane = h.verb(CommandKind::PlaneLog, Target::Node(1));
    assert!(!not_a_plane.ok);
    assert_eq!(
        not_a_plane.error.as_deref(),
        Some("plane_log needs a planeN target")
    );

    // It is a read: no job, and the one side effect is the read the
    // ack waits for.
    let cmd = Command::new("c-log", CommandKind::PlaneLog).with_target(Target::Plane(0));
    let out = h.dispatched(&cmd);
    assert!(out.jobs.is_empty());
    assert_eq!(
        out.effects,
        vec![granite_core::dispatch::SideEffect::ReadPlaneLog {
            address: 0x30,
            plane: 0
        }]
    );
}

#[test]
fn the_plane_update_policy_lives_in_the_nodes_section() {
    let mut h = Harness::new();
    assert_eq!(h.config.nodes.plane_update, UpdatePolicy::Manual);
    h.config.nodes.plane_update = UpdatePolicy::Auto;
    let json = h
        .config
        .section_json(granite_core::config::Section::Nodes)
        .expect("the nodes section");
    assert!(json.contains("\"plane_update\":\"auto\""), "{json}");
}

#[test]
fn modbus_writes_build_the_same_commands() {
    let on = command_from_holding(100, cmd_word::ON, "modbus-1")
        .expect("node 1's command word")
        .expect("a command");
    assert_eq!(on.action, CommandKind::On);
    assert_eq!(on.target, Target::Node(1));

    let coil = command_from_coil(100 + 8, true, "modbus-2")
        .expect("node 9's coil")
        .expect("a command");
    assert_eq!(coil.action, CommandKind::On);
    assert_eq!(coil.target, Target::Node(9));

    let mut h = Harness::new();
    let reply = h.run(&on).0;
    assert!(
        reply.ok,
        "a Modbus-born command goes through the dispatcher"
    );
}

#[test]
fn the_commit_confirm_cycle_closes_over_the_dispatcher() {
    use granite_core::config::Section;

    let mut h = Harness::new();

    // Nothing staged: both verbs say so instead of pretending, which
    // is the 409 the HTTP route answers with.
    for action in [CommandKind::ConfigConfirm, CommandKind::ConfigRevert] {
        let (reply, effects) = h.run(&Command::new("c-0", action));
        assert!(!reply.ok, "{action} with nothing staged");
        assert_eq!(reply.error.as_deref(), Some("nothing is staged"));
        assert!(effects.is_empty(), "and nothing is carried out");
    }

    // A staged section is confirmed, and the ack names what was
    // confirmed so a client knows which cycle it closed.
    h.staged = vec![Section::Net, Section::Switch];
    let (reply, effects) = h.run(&Command::new("c-1", CommandKind::ConfigConfirm));
    assert!(reply.ok);
    assert_eq!(reply.result.as_deref(), Some("confirmed"));
    assert_eq!(
        reply.data,
        Some(serde_json::json!(["net", "switch"])),
        "the sections, by their config keys"
    );
    assert_eq!(effects, vec![SideEffect::ConfirmStaged]);

    // And reverted the same way.
    let (reply, effects) = h.run(&Command::new("c-2", CommandKind::ConfigRevert));
    assert!(reply.ok);
    assert_eq!(reply.result.as_deref(), Some("reverted"));
    assert_eq!(effects, vec![SideEffect::RevertStaged]);

    // The verbs are in the vocabulary both ways round.
    assert_eq!(
        CommandKind::from_str_opt("config_confirm"),
        Some(CommandKind::ConfigConfirm)
    );
    assert_eq!(
        CommandKind::from_str_opt("config_revert"),
        Some(CommandKind::ConfigRevert)
    );
    assert_eq!(CommandKind::ConfigConfirm.as_str(), "config_confirm");
    // They are not plane verbs, so they need no target and no job.
    assert!(!CommandKind::ConfigConfirm.is_plane_verb());
    assert!(!CommandKind::ConfigRevert.is_switch_verb());
}

#[test]
fn a_staged_switch_section_is_confirmed_over_mqtt_without_the_setup_page() {
    use granite_core::config::Section;
    use serde_json::json;

    let mut h = Harness::new();
    // Stage the switch section the way an MQTT client would.
    let set = Command::new("c-1", CommandKind::ConfigSet).with_args(Args {
        section: Some(Section::Switch),
        config: Some(json!({
            "enabled": true,
            "manage": true,
            "host": "10.0.202.5",
            "desired": {"vlans": [{"id": 300, "name": "storage"}]}
        })),
        ..Args::default()
    });
    let (reply, effects) = h.run(&set);
    assert_eq!(reply.result.as_deref(), Some("staged"));
    assert_eq!(effects, vec![SideEffect::StageSection(Section::Switch)]);

    // The platform layer records it; the same client then confirms.
    h.staged = vec![Section::Switch];
    let (reply, effects) = h.run(&Command::new("c-2", CommandKind::ConfigConfirm));
    assert!(reply.ok, "{:?}", reply.error);
    assert_eq!(effects, vec![SideEffect::ConfirmStaged]);
    assert_eq!(reply.data, Some(json!(["switch"])));
}

// ---------------------------------------------------------------------
// The block switch (ADR 0006 component 21)
// ---------------------------------------------------------------------

/// A controller with a managed switch and node 7 on switch port 7.
fn with_switch(h: &mut Harness) {
    h.config.switch.enabled = true;
    h.config.switch.manage = true;
    h.config.switch.host = String::from("10.0.202.5");
    h.config.switch.desired.ports = vec![granite_core::switch::DesiredPort {
        port: 7,
        node: Some(7),
        ..Default::default()
    }];
    h.observed.switch = Some(granite_core::switch::SwitchObs {
        reachable: true,
        ports: vec![granite_core::switch::SwitchPortObs {
            port: 7,
            enabled: true,
            link: true,
            speed: String::from("2.5g"),
            vlan_mode: String::from("access"),
            vlan: Some(100),
            node: Some(7),
            macs: Vec::new(),
            ..Default::default()
        }],
        ..Default::default()
    });
}

#[test]
fn switch_verbs_need_the_section_enabled_and_managed() {
    let mut h = Harness::new();
    let cmd = Command::new("c-1", CommandKind::SwitchReconcile);
    let reply = h.run(&cmd).0;
    assert!(!reply.ok);
    assert_eq!(
        reply.error.as_deref(),
        Some("the switch section is not enabled")
    );

    h.config.switch.enabled = true;
    h.config.switch.host = String::from("10.0.202.5");
    let reply = h.run(&cmd).0;
    assert!(!reply.ok, "reading is allowed, writing is not");
    assert!(
        reply
            .error
            .as_deref()
            .expect("an error")
            .contains("switch.manage is false")
    );

    h.config.switch.manage = true;
    let (reply, effects) = h.run(&cmd);
    assert!(reply.ok);
    assert_eq!(reply.result.as_deref(), Some("accepted"));
    assert_eq!(
        effects,
        vec![SideEffect::Switch(
            granite_core::dispatch::SwitchRequest::one(
                granite_core::dispatch::SwitchVerb::Reconcile
            )
        )]
    );
}

#[test]
fn switch_port_takes_a_port_or_a_node() {
    use granite_core::dispatch::{SwitchRequest, SwitchVerb};

    let mut h = Harness::new();
    with_switch(&mut h);

    let by_port = Command::new("c-1", CommandKind::SwitchPort).with_args(Args {
        port: Some(3),
        enabled: Some(false),
        ..Args::default()
    });
    assert_eq!(
        h.run(&by_port).1,
        vec![SideEffect::Switch(SwitchRequest::one(SwitchVerb::Port {
            port: 3,
            enabled: false,
            force: false
        }))]
    );

    // By node: the port comes from the node-to-port map in `state`.
    let by_node = Command::new("c-2", CommandKind::SwitchPort).with_args(Args {
        node: Some(7),
        enabled: Some(true),
        force: true,
        ..Args::default()
    });
    assert_eq!(
        h.run(&by_node).1,
        vec![SideEffect::Switch(SwitchRequest::one(SwitchVerb::Port {
            port: 7,
            enabled: true,
            force: true
        }))]
    );

    // A node nothing is bound to is refused here, before any traffic.
    let unknown = Command::new("c-3", CommandKind::SwitchPort).with_args(Args {
        node: Some(5),
        enabled: Some(true),
        ..Args::default()
    });
    let reply = h.run(&unknown).0;
    assert!(!reply.ok);
    assert!(
        reply
            .error
            .as_deref()
            .expect("an error")
            .contains("no switch port is bound to node 5")
    );

    // And so is a port the switch does not have, and a command that
    // does not say what to set.
    for args in [
        Args {
            port: Some(12),
            enabled: Some(true),
            ..Args::default()
        },
        Args {
            port: Some(1),
            ..Args::default()
        },
    ] {
        let cmd = Command::new("c-4", CommandKind::SwitchPort).with_args(args);
        assert!(!h.run(&cmd).0.ok);
    }
}

#[test]
fn rebooting_or_resetting_the_switch_needs_the_device_id() {
    use granite_core::dispatch::{SwitchRequest, SwitchVerb};

    let mut h = Harness::new();
    with_switch(&mut h);
    for (action, request) in [
        (
            CommandKind::SwitchReboot,
            SwitchRequest::one(SwitchVerb::Reboot),
        ),
        (
            CommandKind::SwitchFactoryReset,
            SwitchRequest::one(SwitchVerb::FactoryReset),
        ),
    ] {
        let bare = Command::new("c-1", action);
        let reply = h.run(&bare).0;
        assert!(!reply.ok, "{action} without a confirmation");
        assert_eq!(
            reply.error.as_deref(),
            Some("args.confirm must be the device id")
        );

        let confirmed = Command::new("c-2", action).with_args(Args {
            confirm: Some(String::from("granite-test")),
            ..Args::default()
        });
        assert_eq!(
            h.run(&confirmed).1,
            vec![SideEffect::Switch(request)],
            "{action} with the device id"
        );
    }

    // `switch_save` only writes what is already running to flash, so it
    // needs no confirmation.
    let save = Command::new("c-3", CommandKind::SwitchSave);
    assert_eq!(
        h.run(&save).1,
        vec![SideEffect::Switch(SwitchRequest::one(SwitchVerb::Save))]
    );
}

#[test]
fn the_switch_section_is_staged_and_not_saved_straight_through() {
    use granite_core::config::Section;
    use serde_json::json;

    let mut h = Harness::new();
    let cmd = Command::new("c-1", CommandKind::ConfigSet).with_args(Args {
        section: Some(Section::Switch),
        config: Some(json!({
            "enabled": true,
            "manage": true,
            "host": "10.0.202.5",
            "mac": "1c:2a:a3:24:26:7e",
            "uplink_port": 9,
            "desired": {
                "vlans": [{"id": 300, "name": "storage"}],
                "ports": [{"port": 7, "mode": "access", "vlan": 300, "node": 7}]
            }
        })),
        ..Args::default()
    });
    let (reply, effects) = h.run(&cmd);
    assert!(reply.ok, "{:?}", reply.error);
    assert_eq!(
        reply.result.as_deref(),
        Some("staged"),
        "a switch change can cut the controller off, so it is staged"
    );
    assert_eq!(effects, vec![SideEffect::StageSection(Section::Switch)]);
    assert!(h.config.switch.manage);
    assert_eq!(h.config.switch.mac, "1C:2A:A3:24:26:7E", "normalised");
    assert_eq!(h.config.switch.desired.ports[0].vlan, Some(300));
    // The poll periods take their defaults, not zeroes.
    assert_eq!(h.config.switch.poll.stats_s, 5);

    // A desired document that cannot hold is refused, and nothing is
    // staged.
    let bad = Command::new("c-2", CommandKind::ConfigSet).with_args(Args {
        section: Some(Section::Switch),
        config: Some(json!({
            "enabled": true,
            "host": "10.0.202.5",
            "desired": {"ports": [{"port": 1, "mode": "access"}]}
        })),
        ..Args::default()
    });
    let (reply, effects) = h.run(&bad);
    assert!(!reply.ok);
    assert!(
        reply
            .error
            .as_deref()
            .expect("an error")
            .contains("an access port needs \"vlan\"")
    );
    assert!(effects.is_empty());
}

// ---------------------------------------------------------------------
// Two switches (ADR 0006 component 26)
// ---------------------------------------------------------------------

/// A controller that serves two blocks: nodes 1-8 on switch 1, nodes
/// 9-16 on switch 2, both managed.
fn with_two_switches(h: &mut Harness) {
    use granite_core::switch::DesiredPort;

    with_switch(h);
    h.config.switch.desired.ports = vec![DesiredPort {
        port: 7,
        node: Some(7),
        ..Default::default()
    }];
    h.config.switch2.enabled = true;
    h.config.switch2.manage = true;
    h.config.switch2.host = String::from("10.0.202.6");
    h.config.switch2.desired.ports = vec![DesiredPort {
        port: 3,
        node: Some(11),
        ..Default::default()
    }];
    h.observed.switch2 = Some(granite_core::switch::SwitchObs {
        reachable: true,
        ports: vec![granite_core::switch::SwitchPortObs {
            port: 3,
            enabled: true,
            link: true,
            speed: String::from("2.5g"),
            vlan_mode: String::from("access"),
            vlan: Some(100),
            node: Some(11),
            macs: Vec::new(),
            ..Default::default()
        }],
        ..Default::default()
    });
}

#[test]
fn a_switch_command_says_which_switch_or_is_routed_by_its_node() {
    use granite_core::config::SwitchId;
    use granite_core::dispatch::{SwitchRequest, SwitchVerb};
    use granite_core::msg::SwitchArg;

    let mut h = Harness::new();
    with_two_switches(&mut h);

    // Explicit: "switch": 2.
    let explicit = Command::new("c-1", CommandKind::SwitchSave).with_args(Args {
        switch: Some(SwitchArg::Index(2)),
        ..Args::default()
    });
    assert_eq!(
        h.run(&explicit).1,
        vec![SideEffect::Switch(SwitchRequest::new(
            SwitchId::Two,
            SwitchVerb::Save
        ))]
    );

    // By node label: node 11 is on switch 2, and the port comes from
    // that switch's own map.
    let by_node = Command::new("c-2", CommandKind::SwitchPort).with_args(Args {
        node: Some(11),
        enabled: Some(false),
        ..Args::default()
    });
    assert_eq!(
        h.run(&by_node).1,
        vec![SideEffect::Switch(SwitchRequest::new(
            SwitchId::Two,
            SwitchVerb::Port {
                port: 3,
                enabled: false,
                force: false
            }
        ))]
    );

    // A node on the first switch still goes to the first switch.
    let first = Command::new("c-3", CommandKind::SwitchPort).with_args(Args {
        node: Some(7),
        enabled: Some(true),
        ..Args::default()
    });
    assert_eq!(
        h.run(&first).1,
        vec![SideEffect::Switch(SwitchRequest::one(SwitchVerb::Port {
            port: 7,
            enabled: true,
            force: false
        }))]
    );

    // No node and no "switch": switch 1, which is every command of a
    // controller with one switch.
    let bare = Command::new("c-4", CommandKind::SwitchReconcile);
    assert_eq!(
        h.run(&bare).1,
        vec![SideEffect::Switch(SwitchRequest::one(
            SwitchVerb::Reconcile
        ))]
    );

    // Explicit 1 is the same thing.
    let one = Command::new("c-5", CommandKind::SwitchReconcile).with_args(Args {
        switch: Some(SwitchArg::Index(1)),
        ..Args::default()
    });
    assert_eq!(
        h.run(&one).1,
        vec![SideEffect::Switch(SwitchRequest::one(
            SwitchVerb::Reconcile
        ))]
    );

    // A node neither section labels is refused by the verb, as before,
    // and on switch 1.
    let unknown = Command::new("c-6", CommandKind::SwitchPort).with_args(Args {
        node: Some(40),
        enabled: Some(true),
        ..Args::default()
    });
    let reply = h.run(&unknown).0;
    assert!(!reply.ok);
    assert!(
        reply
            .error
            .as_deref()
            .expect("an error")
            .contains("no switch port is bound to node 40"),
        "{reply:?}"
    );
}

#[test]
fn switch_2_is_refused_while_the_section_is_not_enabled() {
    use granite_core::msg::SwitchArg;

    let mut h = Harness::new();
    with_switch(&mut h);
    let cmd = Command::new("c-1", CommandKind::SwitchSave).with_args(Args {
        switch: Some(SwitchArg::Index(2)),
        ..Args::default()
    });
    let (reply, effects) = h.run(&cmd);
    assert!(!reply.ok);
    assert_eq!(
        reply.error.as_deref(),
        Some("the switch2 section is not enabled")
    );
    assert!(effects.is_empty());

    // And a switch number that is not one of the two.
    let three = Command::new("c-2", CommandKind::SwitchSave).with_args(Args {
        switch: Some(SwitchArg::Index(3)),
        ..Args::default()
    });
    let reply = h.run(&three).0;
    assert!(!reply.ok);
    assert_eq!(
        reply.error.as_deref(),
        Some("args.switch must be 1 or 2, not 3")
    );

    // An enabled but unmanaged switch2 refuses a write in its own
    // name.
    h.config.switch2.enabled = true;
    h.config.switch2.host = String::from("10.0.202.6");
    let reply = h.run(&cmd).0;
    assert!(!reply.ok);
    assert_eq!(
        reply.error.as_deref(),
        Some("switch2.manage is false, so the controller does not write to the switch")
    );
}

#[test]
fn the_second_switch_section_is_staged_like_the_first() {
    use granite_core::config::Section;
    use serde_json::json;

    let mut h = Harness::new();
    let cmd = Command::new("c-1", CommandKind::ConfigSet).with_args(Args {
        section: Some(Section::Switch2),
        config: Some(json!({
            "enabled": true,
            "manage": true,
            "host": "10.0.202.6",
            "desired": {"ports": [{"port": 1, "mode": "access", "vlan": 300, "node": 9}]}
        })),
        ..Args::default()
    });
    let (reply, effects) = h.run(&cmd);
    assert!(reply.ok, "{:?}", reply.error);
    assert_eq!(reply.result.as_deref(), Some("staged"));
    assert_eq!(effects, vec![SideEffect::StageSection(Section::Switch2)]);
    assert!(h.config.switch2.manage);
    assert!(
        !h.config.switch.enabled,
        "the other switch is not touched, let alone re-applied"
    );

    // The cross checks run whichever section is being set: the same
    // node on both is refused, and nothing is staged.
    h.config.switch.enabled = true;
    h.config.switch.host = String::from("10.0.202.5");
    h.config.switch.desired.ports = vec![granite_core::switch::DesiredPort {
        port: 4,
        node: Some(9),
        ..Default::default()
    }];
    let clash = Command::new("c-2", CommandKind::ConfigSet).with_args(Args {
        section: Some(Section::Switch2),
        config: Some(json!({
            "enabled": true,
            "host": "10.0.202.6",
            "desired": {"ports": [{"port": 1, "mode": "access", "vlan": 300, "node": 9}]}
        })),
        ..Args::default()
    });
    let (reply, effects) = h.run(&clash);
    assert!(!reply.ok);
    assert!(
        reply
            .error
            .as_deref()
            .expect("an error")
            .contains("node 9 is on switch port 4 and on switch2 port 1"),
        "{reply:?}"
    );
    assert!(effects.is_empty());
}

/// ADR 0001 component 27: a pull over plain HTTP is allowed because the
/// hash comes over the authenticated command channel, and nothing is
/// pulled without that hash.
#[test]
fn an_ota_pull_needs_a_hash_and_a_known_scheme() {
    const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    let mut h = Harness::new();

    let ota = |url: &str, sha: Option<&str>| {
        Command::new("c-1", CommandKind::Ota).with_args(Args {
            url: Some(String::from(url)),
            sha256: sha.map(String::from),
            ..Args::default()
        })
    };

    // https with a hash: what it always was.
    let (reply, effects) = h.run(&ota("https://host/granite.bin", Some(SHA)));
    assert!(reply.ok, "{reply:?}");
    assert_eq!(
        effects,
        vec![SideEffect::Ota {
            url: String::from("https://host/granite.bin"),
            sha256: String::from(SHA),
        }]
    );

    // http with a hash: accepted now, and it saves the second TLS
    // session.
    let (reply, effects) = h.run(&ota("http://host/granite.bin", Some(SHA)));
    assert!(reply.ok, "{reply:?}");
    assert_eq!(
        effects,
        vec![SideEffect::Ota {
            url: String::from("http://host/granite.bin"),
            sha256: String::from(SHA),
        }]
    );

    // No hash at all: refused, whatever the scheme.
    for url in ["http://host/granite.bin", "https://host/granite.bin"] {
        let (reply, effects) = h.run(&ota(url, None));
        assert!(!reply.ok, "{url} without a hash");
        assert!(effects.is_empty());
    }

    // A hash that is not 64 hex digits, and a scheme that is not HTTP.
    let (reply, _) = h.run(&ota("https://host/granite.bin", Some("beef")));
    assert!(!reply.ok);
    let (reply, _) = h.run(&ota("https://host/granite.bin", Some(&SHA.replace('0', "z"))));
    assert!(!reply.ok, "non-hex digits");
    let (reply, _) = h.run(&ota("ftp://host/granite.bin", Some(SHA)));
    assert!(
        reply
            .error
            .as_deref()
            .expect("an error")
            .contains("http:// or https://"),
        "{reply:?}"
    );
    let (reply, _) = h.run(&ota("", Some(SHA)));
    assert!(!reply.ok);
}
