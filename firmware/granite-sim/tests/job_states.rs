//! Jobs that something else crosses (ADR 0008): a second verb on a busy
//! node, a plane that reboots or goes away in the middle, a cut that
//! never reached the link, and a rail-on verb that has to say why it
//! failed.
//!
//! The planes are the simulator's real `plane-logic` ones, the client is
//! polled as the firmware polls it, and every job goes through the
//! [`JobLog`], so what is checked is what a client of the API reads.

use granite_core::hal::{LinkError, PlaneLink};
use granite_core::jobs::{JobLog, SubmittedJob};
use granite_core::msg::{CommandKind, Reply};
use granite_core::observed::Observed;
use granite_core::plane::{
    ClientEvent, DesiredConfig, FinishedJob, JobId, JobOutcome, NodeCommand, NodeOptions,
    PlaneClient, PowerState, SlotLatch,
};
use granite_core::{NodeId, Target};
use granite_proto::{
    BLK_CONFIG_W, BLK_CTRL, Config as ConfigRecord, PowerLimit, ResultCode, SlotStatus,
};
use granite_sim::Scenario;
use granite_sim::planes::{FakePlaneLink, PLANE_TICK_MS};
use granite_sim::scenario::{PlaneScenario, PlaneSlotScenario};

const POLL_MS: u64 = PLANE_TICK_MS;
const SEED: u32 = 0x5EED_1234;

/// The tag of CTRL 0x40, the rail: the only command a cut stage sends.
const TAG_ENABLE: u8 = 0x40;

/// The simulator's link with two things a test needs: a log of the CTRL
/// writes that arrived, and a link that dies on the first rail write.
struct Tap {
    planes: FakePlaneLink,
    /// The first record's tag after the sequence number, per CTRL write
    /// the link carried.
    ctrl: Vec<u8>,
    /// CONFIG_W writes the link carried.
    config_writes: u32,
    /// The next rail write NAKs and nothing answers after it.
    die_on_enable: bool,
    dead: bool,
}

impl PlaneLink for Tap {
    fn write_read(&mut self, addr: u8, req: &[u8], resp: &mut [u8]) -> Result<usize, LinkError> {
        if self.dead {
            return Err(LinkError::Nak);
        }
        self.planes.write_read(addr, req, resp)
    }

    fn write(&mut self, addr: u8, frame: &[u8]) -> Result<(), LinkError> {
        // block, index, length, then records of tag, length, value; the
        // sequence number is the first record of a CTRL write.
        let tag = (frame[0] == BLK_CTRL).then(|| {
            let seq_len = usize::from(frame[4]);
            frame[5 + seq_len]
        });
        if self.die_on_enable && tag == Some(TAG_ENABLE) {
            self.dead = true;
        }
        if self.dead {
            return Err(LinkError::Nak);
        }
        self.planes.write(addr, frame)?;
        self.ctrl.extend(tag);
        self.config_writes += u32::from(frame[0] == BLK_CONFIG_W);
        Ok(())
    }

    fn event_nodes(&mut self) -> u8 {
        self.planes.event_nodes()
    }

    fn sync(&mut self, epoch: u32) -> Result<(), LinkError> {
        self.planes.sync(epoch)
    }
}

struct Rig {
    link: Tap,
    client: PlaneClient,
    log: JobLog,
    now_ms: u64,
    events: Vec<ClientEvent>,
    finished: Vec<(FinishedJob, Option<Reply>)>,
}

impl Rig {
    /// Plane 0x30 with four running hosts (nodes 1-4) and plane 0x31
    /// with two (nodes 9 and 10), found and read.
    fn new() -> Self {
        let slots = |n: u8| {
            (0..n)
                .map(|slot| PlaneSlotScenario {
                    slot,
                    host_on: true,
                    load_ma: 1_000,
                    ..Default::default()
                })
                .collect()
        };
        let plane = |address, units: Vec<u8>, n| PlaneScenario {
            address,
            units,
            blink_window_ms: Some([100, 500]),
            slots: slots(n),
            ..Default::default()
        };
        let mut scenario = Scenario {
            planes: vec![plane(0x30, vec![0, 1], 4), plane(0x31, vec![0], 2)],
            ..Default::default()
        };
        scenario.normalise();
        let mut rig = Rig {
            link: Tap {
                planes: FakePlaneLink::from_scenario(&scenario),
                ctrl: Vec::new(),
                config_writes: 0,
                die_on_enable: false,
                dead: false,
            },
            client: PlaneClient::new(SEED),
            log: JobLog::new(),
            now_ms: 0,
            events: Vec::new(),
            finished: Vec::new(),
        };
        while rig.now_ms < 2_000 {
            rig.now_ms += POLL_MS;
            rig.link.planes.tick(rig.now_ms);
        }
        rig.run(3_000);
        rig
    }

    fn step(&mut self) {
        self.now_ms += POLL_MS;
        self.link.planes.tick(self.now_ms);
        self.client.poll(self.now_ms, &mut self.link);
        self.events.append(&mut self.client.drain_events());
        for job in self.client.drain_jobs() {
            let reply = self.log.finish(&job, self.now_ms).reply;
            self.finished.push((job, reply));
        }
    }

    fn run(&mut self, ms: u64) {
        let until = self.now_ms + ms;
        while self.now_ms < until {
            self.step();
        }
    }

    fn run_until(&mut self, ms: u64, done: impl Fn(&Rig) -> bool) -> bool {
        let until = self.now_ms + ms;
        while self.now_ms < until && !done(self) {
            self.step();
        }
        done(self)
    }

    fn submit(&mut self, command: NodeCommand) -> JobId {
        let nodes = command.nodes();
        let verb = CommandKind::from_str_opt(command.verb()).expect("a verb");
        let job = self.client.submit(self.now_ms, command);
        self.log.note(
            &format!("c-{job}"),
            verb,
            Target::Node(nodes[0]),
            &[SubmittedJob::new(job, nodes)],
            self.now_ms,
        );
        job
    }

    /// Run until the job has ended, at most `ms`.
    fn end(&mut self, job: JobId, ms: u64) -> (FinishedJob, Reply) {
        assert!(
            self.run_until(ms, |r| r.finished.iter().any(|(j, _)| j.id == job)),
            "job {job} did not end inside {ms} ms"
        );
        let (job, reply) = self
            .finished
            .iter()
            .find(|(j, _)| j.id == job)
            .expect("just checked");
        (job.clone(), reply.clone().expect("an ack"))
    }

    fn done(&mut self, command: NodeCommand, ms: u64) {
        let job = self.submit(command);
        let (job, _) = self.end(job, ms);
        assert_eq!(job.outcome, JobOutcome::Done, "{:?}", job.command);
    }

    fn power(&self, node: NodeId) -> PowerState {
        self.client
            .node(node)
            .map_or(PowerState::Unknown, |n| n.power)
    }

    /// The rail as the plane's hardware has it, whatever the client has
    /// read.
    fn rail(&mut self, node: NodeId) -> bool {
        let (address, slot) = granite_core::plane::node_location(node).expect("a node id");
        self.slot(address, slot).pgd
    }

    fn slot(&mut self, address: u8, slot: u8) -> &mut plane_logic::sim::FakeSlot {
        self.link
            .planes
            .plane_mut(address)
            .expect("a plane")
            .slot_mut(slot)
            .expect("a slot")
    }

    /// Take the host out of a slot: no press is felt, no LED lights.
    fn unplug_host(&mut self, address: u8, slot: u8) {
        let slot = self.slot(address, slot);
        slot.node.on = false;
        slot.node.min_press_ms = u32::MAX;
        // Long enough for the plane to call the LED dark.
        self.run(2_000);
    }

    fn enables(&self) -> usize {
        self.link.ctrl.iter().filter(|t| **t == TAG_ENABLE).count()
    }
}

/// `off` must not be answered "already done" while something on the node
/// is about to bring the rail back.
fn assert_conflict(rig: &mut Rig, command: NodeCommand) {
    let job = rig.submit(command.clone());
    let (job, reply) = rig.end(job, 5_000);
    assert!(
        !job.already_off,
        "{command:?} was answered from the rail alone"
    );
    assert_eq!(job.outcome, JobOutcome::Failed, "{command:?}");
    assert_eq!(job.code, Some(ResultCode::Conflict), "{command:?}");
    assert_eq!(reply.error.as_deref(), Some("failed: conflict"));
    assert!(!reply.hard_cut, "{command:?} cut nothing");
}

#[test]
fn off_during_the_off_phase_of_a_cycle_is_a_conflict() {
    let mut rig = Rig::new();
    let cycle = rig.submit(NodeCommand::cycle(2));
    assert!(rig.run_until(4_000, |r| r.power(2) == PowerState::Off));

    assert_conflict(&mut rig, NodeCommand::PowerOff { node: 2 });
    assert_conflict(&mut rig, NodeCommand::off(2));

    let (cycle, _) = rig.end(cycle, 60_000);
    assert_eq!(cycle.outcome, JobOutcome::Done);
    assert!(rig.rail(2), "the cycle ended as it promised");
    // The node is free again.
    rig.done(NodeCommand::PowerOff { node: 2 }, 5_000);
}

#[test]
fn off_during_the_hold_of_a_cycle_without_a_front_panel_is_a_conflict() {
    let mut rig = Rig::new();
    rig.client.set_no_front_panel(1 << 9);
    let opts = NodeOptions::DEFAULT.without_front_panel();
    let cycle = rig.submit(NodeCommand::cycle(10).with_opts(opts));
    assert!(rig.run_until(4_000, |r| r.power(10) == PowerState::Off));

    // The plane runs nothing here, the wait is the controller's own: a
    // write would be taken and undone by the cycle's second stage.
    assert_conflict(&mut rig, NodeCommand::PowerOff { node: 10 });
    assert_conflict(&mut rig, NodeCommand::off(10).with_opts(opts));

    let (cycle, _) = rig.end(cycle, 60_000);
    assert_eq!(cycle.outcome, JobOutcome::Done);
    assert!(rig.rail(10));
}

#[test]
fn off_during_a_stagger_is_a_conflict() {
    let mut rig = Rig::new();
    for node in [1, 2, 3] {
        rig.done(NodeCommand::PowerOff { node }, 5_000);
    }
    assert!(rig.run_until(3_000, |r| (1..=3).all(|n| r.power(n) == PowerState::Off)));
    let group = rig.submit(NodeCommand::on_all_of(vec![1, 2, 3], vec![1, 2, 3]));
    rig.run(500);
    assert!(!rig.rail(3), "node 3's turn has not come");

    assert_conflict(&mut rig, NodeCommand::PowerOff { node: 3 });

    let (group, _) = rig.end(group, 120_000);
    assert_eq!(group.outcome, JobOutcome::Done);
    assert!(rig.rail(3), "the group brought it up");
}

/// The same with a sequence this client did not start: the controller
/// restarted in the middle of a cycle.
#[test]
fn off_during_a_cycle_of_the_controllers_last_life_is_a_conflict() {
    let mut rig = Rig::new();
    rig.submit(NodeCommand::cycle(2));
    assert!(rig.run_until(4_000, |r| r.power(2) == PowerState::Off));
    rig.client = PlaneClient::new(SEED ^ 0x55);
    rig.log = JobLog::new();
    assert!(rig.run_until(2_000, |r| r.power(2) == PowerState::Off));

    assert_conflict(&mut rig, NodeCommand::PowerOff { node: 2 });
}

/// A plane that restarts inside one poll period is never "lost". The
/// sequence it had accepted is gone, and so is its result.
#[test]
fn a_plane_reboot_ends_the_job_it_had_accepted() {
    let mut rig = Rig::new();
    rig.link
        .planes
        .plane_mut(0x30)
        .expect("0x30")
        .ignore_pwr(0, true);
    let off = rig.submit(NodeCommand::off(1));
    rig.run(3_000);
    let writes = rig.link.ctrl.len();
    rig.link
        .planes
        .plane_mut(0x30)
        .expect("0x30")
        .reboot(plane_logic::reset_cause::WATCHDOG);

    let (off, reply) = rig.end(off, 5_000);
    assert_eq!(off.outcome, JobOutcome::LinkLost, "{:?}", off.code);
    assert_eq!(reply.error.as_deref(), Some("link_lost"));
    assert!(!off.rail_cut);
    rig.run(5_000);
    assert_eq!(rig.link.ctrl.len(), writes, "a power verb is never resent");
    assert!(
        !rig.events
            .iter()
            .any(|e| matches!(e, ClientEvent::PlaneLost { .. })),
        "the plane was never lost"
    );
}

/// The same when the reboot came before the client had seen the plane
/// take the write: a second press could undo the first.
#[test]
fn a_write_from_before_a_reboot_is_not_sent_again() {
    let mut rig = Rig::new();
    let press = rig.submit(NodeCommand::Press {
        node: 1,
        switch: granite_core::hal::Switch::Pwr,
        ms: 5_000,
    });
    assert!(rig.run_until(2_000, |r| !r.link.ctrl.is_empty()));
    rig.link
        .planes
        .plane_mut(0x30)
        .expect("0x30")
        .reboot(plane_logic::reset_cause::WATCHDOG);
    let (press, _) = rig.end(press, 5_000);
    assert_eq!(press.outcome, JobOutcome::LinkLost);
    rig.run(5_000);
    assert_eq!(rig.link.ctrl.len(), 1, "one press, sent once");
}

#[test]
fn a_plane_lost_during_the_hold_ends_the_cycle() {
    let mut rig = Rig::new();
    rig.client.set_no_front_panel(1 << 9);
    let opts = NodeOptions::DEFAULT.without_front_panel();
    let cycle = rig.submit(NodeCommand::cycle(10).with_opts(opts));
    assert!(rig.run_until(4_000, |r| r.power(10) == PowerState::Off));
    let enables = rig.enables();

    rig.link
        .planes
        .plane_mut(0x31)
        .expect("0x31")
        .drop_transactions(2);
    let (cycle, reply) = rig.end(cycle, 3_000);
    assert_eq!(cycle.outcome, JobOutcome::LinkLost);
    assert_eq!(reply.error.as_deref(), Some("link_lost"));

    // The plane comes back at the next scan; the second stage does not.
    assert!(rig.run_until(15_000, |r| r.client.plane(0x31).is_some()));
    rig.run(10_000);
    assert_eq!(rig.enables(), enables, "the rail-on stage went out anyway");
    assert!(!rig.rail(10));
}

/// `rail_cut` says the controller took the rail down. A cut that was
/// decided and never delivered did not.
#[test]
fn a_cut_that_never_left_is_not_a_rail_cut() {
    let mut rig = Rig::new();
    // A host behind a dead front panel: the plane's own sequence ends Ok
    // with the rail up, so the controller has to cut it.
    rig.unplug_host(0x30, 0);
    rig.link.die_on_enable = true;
    let off = rig.submit(NodeCommand::force_off(1));
    let (off, reply) = rig.end(off, 30_000);
    assert_eq!(off.outcome, JobOutcome::LinkLost);
    assert!(!off.rail_cut && !reply.rail_cut, "no cut ever went out");
    assert!(rig.rail(1));

    // And one that did go out is.
    let mut rig = Rig::new();
    rig.unplug_host(0x30, 0);
    let off = rig.submit(NodeCommand::force_off(1));
    let (off, reply) = rig.end(off, 30_000);
    assert_eq!(off.outcome, JobOutcome::Done);
    assert!(off.rail_cut && reply.rail_cut);
}

/// "on: failed: failed" said nothing. The plane knows: the rail is up,
/// PWR was pressed and the host's light never came.
#[test]
fn an_on_without_a_host_says_no_host_light() {
    let mut rig = Rig::new();
    rig.unplug_host(0x30, 1);
    let on = rig.submit(NodeCommand::on(2));
    let (on, reply) = rig.end(on, 60_000);
    assert_eq!(on.outcome, JobOutcome::Failed);
    assert_eq!(on.code, Some(ResultCode::Failed), "the plane's own result");
    assert_eq!(on.latched, None);
    assert_eq!(reply.error.as_deref(), Some("failed: no_host_light"));
    let json: serde_json::Value =
        serde_json::from_str(&reply.to_json().expect("json")).expect("json");
    assert_eq!(json["outcome"], "failed");
    assert_eq!(json["code"], "no_host_light");
    assert!(rig.rail(2), "the rail is up");
    assert_eq!(
        rig.log.last(2).and_then(|l| l.result.clone()).as_deref(),
        Some("failed: no_host_light")
    );
}

#[test]
fn an_on_that_fails_on_a_tripped_slot_names_the_latch() {
    let mut rig = Rig::new();
    rig.done(NodeCommand::PowerOff { node: 3 }, 5_000);
    rig.run(1_500);
    // The module holds OV_KILL past the switch-on blanking: the slot
    // latches, stays dark, and the plane's wait for a light fails.
    rig.slot(0x30, 2).startup_ov_kill_ms = 60_000;
    let on = rig.submit(NodeCommand::on(3));
    let (on, reply) = rig.end(on, 60_000);
    assert_eq!(on.outcome, JobOutcome::Failed);
    assert_eq!(on.latched, Some(SlotLatch::Tripped));
    assert_eq!(reply.error.as_deref(), Some("slot latched: tripped"));
    assert!(
        rig.client
            .node(3)
            .is_some_and(|n| n.status.contains(SlotStatus::TRIPPED))
    );
}

/// A plane that has just come back has said nothing about its slots yet.
/// That is not "the slot is empty".
#[test]
fn a_verb_right_after_a_plane_returns_is_not_refused() {
    let mut rig = Rig::new();
    rig.link
        .planes
        .plane_mut(0x31)
        .expect("0x31")
        .drop_transactions(2);
    assert!(rig.run_until(5_000, |r| r.client.plane(0x31).is_none()));
    assert!(rig.run_until(15_000, |r| r.client.plane(0x31).is_some()));
    // The dispatcher works from the snapshot, and lets it through too.
    let mut observed = Observed::new();
    observed.refresh_planes(&rig.client);
    let plane = observed.plane(1).expect("plane 1");
    assert_eq!(plane.ts_ms, 0, "nothing of it was read since it returned");
    assert!(plane.info_ms != 0);
    rig.done(NodeCommand::PowerOff { node: 9 }, 5_000);
    assert!(!rig.rail(9));
}

// --- config sets (audit C5) --------------------------------------------

fn limit(slot: u8, watts: u16) -> DesiredConfig {
    DesiredConfig::new(
        vec![ConfigRecord::PowerLimit(PowerLimit { slot, watts })],
        None,
    )
}

#[test]
fn a_config_set_the_plane_will_not_take_is_refused() {
    let mut rig = Rig::new();
    let hash = rig.client.plane(0x30).expect("0x30").config_hash;
    // Slot 9 does not exist: the plane drops the whole set.
    rig.client.set_plane_config(0x30, limit(9, 7_500));
    rig.run(15_000);
    assert_eq!(rig.client.plane(0x30).expect("0x30").config_hash, hash);
    let refused = |e: &&ClientEvent| matches!(e, ClientEvent::ConfigRefused { address: 0x30 });
    assert_eq!(rig.events.iter().filter(refused).count(), 1);
    assert!(
        !rig.events
            .iter()
            .any(|e| matches!(e, ClientEvent::ConfigPushed { .. })),
        "a refused set was reported as stored"
    );
    let config = rig.client.plane_config(0x30).expect("the set");
    assert!(config.is_refused());
    assert_eq!(config.stored_hash(), None);
}

/// The hash of a set is not known before it was stored once, so the
/// first push has to be recognised by the hash moving - and a plane that
/// already holds the set stores it again without the hash moving.
#[test]
fn a_config_set_is_written_once() {
    let mut rig = Rig::new();
    rig.client.set_plane_config(0x30, limit(0, 7_500));
    rig.run(5_000);
    assert_eq!(rig.link.config_writes, 1);

    rig.client = PlaneClient::new(SEED ^ 0x55);
    rig.client.set_plane_config(0x30, limit(0, 7_500));
    rig.events.clear();
    rig.run(10_000);
    assert_eq!(rig.link.config_writes, 2, "one push of the new client");
    assert!(
        rig.events
            .iter()
            .any(|e| matches!(e, ClientEvent::ConfigPushed { address: 0x30, .. }))
    );
}
