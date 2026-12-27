//! One job as one value with one state (ADR 0008).
//!
//! A verb becomes a job: one or more stages of CTRL writes, with waits
//! and questions about the slot between them. Where a job stands is a
//! [`JobState`], and [`step`] is the only thing that moves it. `step` is
//! pure: it sees what happened as a [`JobEvent`] and says what to do
//! about it as a [`JobAction`]; the link, the clock and the queues are
//! [`super::PlaneClient`]'s.
//!
//! ```text
//!            +-- delay ------> Holding ---- time ----+
//!            |                                       v
//!  begin ----+-- nothing --------------------------> Sending --+
//!     ^      |                                       ^         |
//!     |      +-- condition --> Watching -- needed ---+         | last
//!     |                           |                            | result
//!     +---- the next stage -------|----------------------------+
//!                                 | not needed                 |
//!                                 v                            v
//!                               Done <---- the slot ---- CheckingLatch
//! ```
//!
//! A deadline, a lost plane or a lost write goes to [`JobState::Done`]
//! from everywhere, and nothing leaves `Done`.

use alloc::vec::Vec;

use granite_proto::ResultCode;

use super::client::job_timeout_ms;
use super::command::{
    Command, HOST_RUNNING_CONFIRM_MS, JobId, JobOutcome, STAGE_WATCH_MS, SlotLatch, StageCondition,
    Step, outcome_of, severity,
};
use super::node_location;

/// What a job is, as opposed to where it stands: nothing in here changes
/// once it was submitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobSpec {
    /// The id [`super::PlaneClient::submit`] gave out.
    pub id: JobId,
    /// What was asked for.
    pub command: Command,
    /// The stages of CTRL writes it becomes.
    pub stages: Vec<Vec<Step>>,
    /// The plane address and slot whose telemetry answers for the job:
    /// the one node of a single-node verb.
    pub place: Option<(u8, u8)>,
    /// When it was submitted \[ms\].
    pub submitted_ms: u64,
    /// When the client gives up on it \[ms\].
    pub deadline_ms: u64,
}

impl JobSpec {
    /// The job a command becomes when it is submitted now.
    pub fn new(id: JobId, command: Command, now_ms: u64) -> Self {
        JobSpec {
            id,
            stages: command.stages(),
            place: command.nodes().first().and_then(|n| node_location(*n)),
            submitted_ms: now_ms,
            // The deadline follows the command: a node whose soft-off
            // window is an hour gets its hour.
            deadline_ms: now_ms.saturating_add(job_timeout_ms(&command)),
            command,
        }
    }

    /// True when a job in `state` still needs something of the plane at
    /// `address` beyond the writes the client has queued or in flight:
    /// an answer about the slot, or a stage that has not gone out.
    pub fn still_needs(&self, state: &JobState, address: u8) -> bool {
        let from = match *state {
            JobState::Sending { stage, .. } => stage + 1,
            JobState::Holding { stage, .. } | JobState::Watching { stage, .. } => stage,
            JobState::CheckingLatch { .. } => {
                return self.place.is_some_and(|(a, _)| a == address);
            }
            JobState::Done(_) => return false,
        };
        self.stages
            .iter()
            .skip(from)
            .flatten()
            .any(|step| step.address == address)
    }
}

/// How far the controller's own rail cut is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cut {
    /// The stage is not a cut.
    No,
    /// Decided, and not on the link yet.
    Queued,
    /// The link carried it.
    Sent,
}

/// Where a job stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    /// The writes of a stage are queued or on the plane.
    Sending {
        /// Which stage.
        stage: usize,
        /// Writes of it with no final result yet.
        outstanding: usize,
        /// The worst result so far that still counts.
        worst: Option<ResultCode>,
        /// Whether the stage is the controller's own rail cut.
        cut: Cut,
    },
    /// The stage waits out a delay of its own before it goes out.
    Holding {
        /// Which stage.
        stage: usize,
        /// When it goes out \[ms\].
        until_ms: u64,
        /// The worst result so far that still counts.
        worst: Option<ResultCode>,
    },
    /// The stage waits for the slot to say whether it is needed at all
    /// (ADR 0004, "`force_off` always ends with the rail down").
    Watching {
        /// Which stage.
        stage: usize,
        /// The question.
        condition: StageCondition,
        /// A SUMMARY has to be newer than this to count \[ms\]: anything
        /// older was composed while the stage before was running.
        after_ms: u64,
        /// When the watch gives up \[ms\].
        until_ms: u64,
        /// Since when every fresh reading has met the condition \[ms\]:
        /// where [`HOST_RUNNING_CONFIRM_MS`] is counted from.
        above_since_ms: Option<u64>,
        /// The worst result so far: what the job ends with when the
        /// stage is not needed.
        worst: Option<ResultCode>,
    },
    /// The last stage of a rail-on verb is over, and the slot has the
    /// last word on what came of it: a latch, and after a failure the
    /// reason for it (ADR 0004, "As built"; ADR 0009 component 2).
    CheckingLatch {
        /// When the last stage ended \[ms\].
        since_ms: u64,
        /// When the check gives up \[ms\].
        until_ms: u64,
        /// What the plane answered.
        code: ResultCode,
    },
    /// Over. Never left.
    Done(JobEnd),
}

/// How a job ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JobEnd {
    /// The outcome.
    pub outcome: JobOutcome,
    /// The worst result code a plane gave, for the outcomes that rest on
    /// one.
    pub code: Option<ResultCode>,
    /// The controller took the rail down itself: the cut was carried by
    /// the link, not only decided.
    pub rail_cut: bool,
    /// The latch the slot of a rail-on verb reported.
    pub latched: Option<SlotLatch>,
    /// The verb failed because the host's light never came.
    pub no_host_light: bool,
    /// An off verb found the rail off and nothing was sent.
    pub already_off: bool,
    /// When \[ms\].
    pub at_ms: u64,
}

impl JobEnd {
    fn of(outcome: JobOutcome, code: Option<ResultCode>, at_ms: u64) -> Self {
        JobEnd {
            outcome,
            code,
            rail_cut: false,
            latched: None,
            no_host_light: false,
            already_off: false,
            at_ms,
        }
    }

    /// The end the plane's results earned.
    fn earned(worst: Option<ResultCode>, at_ms: u64) -> Self {
        JobEnd::of(worst.map_or(JobOutcome::Done, outcome_of), worst, at_ms)
    }
}

/// What the client knows about the command before anything is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    /// Nothing speaks against it.
    Go,
    /// The node, unit or plane is not there.
    Absent,
    /// An off verb on a rail that is off, with nothing running that
    /// could bring it back.
    AlreadyOff,
    /// Another job holds back a stage that brings the node's rail up. It
    /// would undo what this one reported, so this one is turned down as
    /// the plane turns down a verb on a busy slot.
    Conflict,
}

/// What one slot reported, reduced to what a job asks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotView {
    /// When it was read \[ms\].
    pub at_ms: u64,
    /// The plane holds the rail on.
    pub enabled: bool,
    /// The host's LED is dark.
    pub dark: bool,
    /// The slot draws more than `nodes.host_running_w`.
    pub drawing: bool,
    /// What holds the slot down, if anything does.
    pub latch: Option<SlotLatch>,
    /// The plane waited for the host's light after the rail came up and
    /// did not see it. Only the SLOT block says so.
    pub no_host_light: bool,
}

/// What can happen to a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobEvent {
    /// The link carried one write of a stage.
    WriteSent {
        /// Which stage.
        stage: usize,
    },
    /// One write of a stage has its final result.
    WriteResult {
        /// Which stage.
        stage: usize,
        /// The plane's answer.
        code: ResultCode,
        /// Now \[ms\].
        now_ms: u64,
    },
    /// The result of a write will never come: the resends ran out, or
    /// the plane rebooted and forgot it.
    WriteLost {
        /// Now \[ms\].
        now_ms: u64,
    },
    /// A plane the job needs stopped answering.
    PlaneLost {
        /// Now \[ms\].
        now_ms: u64,
    },
    /// A SUMMARY with the job's slot in it.
    Summary(SlotView),
    /// The SLOT block of the job's slot.
    Slot(SlotView),
    /// Time passed.
    Tick {
        /// Now \[ms\].
        now_ms: u64,
    },
}

/// What the client has to do for a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobAction {
    /// Queue the writes of this stage.
    SendStage(usize),
    /// Queue the writes of this stage, which is the controller's own
    /// rail cut.
    Cut(usize),
    /// Read the SLOT block of the job's slot soon: the answer is in
    /// there and in no other block.
    ReadSlot,
    /// Report the end and drop the job.
    Finish,
}

/// A state and what comes with it. One transition never needs two
/// actions, so there is no list to allocate.
pub type Next = (JobState, Option<JobAction>);

/// Where a job starts.
pub fn begin(spec: &JobSpec, admission: Admission, now_ms: u64) -> Next {
    match admission {
        Admission::Go => enter_stage(spec, 0, None, now_ms),
        Admission::Absent => done(JobEnd::of(JobOutcome::Absent, None, now_ms)),
        Admission::Conflict => done(JobEnd::of(
            JobOutcome::Failed,
            Some(ResultCode::Conflict),
            now_ms,
        )),
        Admission::AlreadyOff => done(JobEnd {
            already_off: true,
            ..JobEnd::of(JobOutcome::Done, None, now_ms)
        }),
    }
}

/// Move a job on by one event.
pub fn step(spec: &JobSpec, state: JobState, event: JobEvent) -> Next {
    if matches!(state, JobState::Done(_)) {
        return (state, None);
    }
    // What ends a job from every state. No result code goes with these:
    // whatever a plane said before is not how it ended.
    let cut_short = match event {
        JobEvent::PlaneLost { now_ms } | JobEvent::WriteLost { now_ms } => {
            Some((JobOutcome::LinkLost, now_ms))
        }
        JobEvent::Tick { now_ms } if now_ms > spec.deadline_ms => {
            Some((JobOutcome::TimedOut, now_ms))
        }
        _ => None,
    };
    if let Some((outcome, now_ms)) = cut_short {
        return done(JobEnd {
            rail_cut: matches!(state, JobState::Sending { cut: Cut::Sent, .. }),
            ..JobEnd::of(outcome, None, now_ms)
        });
    }
    match (state, event) {
        (
            JobState::Sending {
                stage,
                outstanding,
                worst,
                cut: Cut::Queued,
            },
            JobEvent::WriteSent { stage: sent },
        ) if sent == stage => (
            JobState::Sending {
                stage,
                outstanding,
                worst,
                cut: Cut::Sent,
            },
            None,
        ),
        (
            JobState::Sending {
                stage,
                outstanding,
                worst,
                cut,
            },
            JobEvent::WriteResult {
                stage: answered,
                code,
                now_ms,
            },
        ) if answered == stage => {
            let worst = match worst {
                Some(w) if severity(w) >= severity(code) => w,
                _ => code,
            };
            let outstanding = outstanding.saturating_sub(1);
            if outstanding > 0 {
                return (
                    JobState::Sending {
                        stage,
                        outstanding,
                        worst: Some(worst),
                        cut,
                    },
                    None,
                );
            }
            stage_over(spec, stage, worst, cut, now_ms)
        }
        (
            JobState::Holding {
                stage,
                until_ms,
                worst,
            },
            JobEvent::Tick { now_ms },
        ) if now_ms >= until_ms => send(spec, stage, worst, Cut::No),
        (JobState::Watching { .. }, _) => watch(spec, state, event),
        (JobState::CheckingLatch { .. }, _) => check(spec, state, event),
        _ => (state, None),
    }
}

fn done(end: JobEnd) -> Next {
    (JobState::Done(end), Some(JobAction::Finish))
}

/// Send a stage's writes.
fn send(spec: &JobSpec, stage: usize, worst: Option<ResultCode>, cut: Cut) -> Next {
    (
        JobState::Sending {
            stage,
            outstanding: spec.stages.get(stage).map_or(0, Vec::len),
            worst,
            cut,
        },
        Some(match cut {
            Cut::No => JobAction::SendStage(stage),
            Cut::Queued | Cut::Sent => JobAction::Cut(stage),
        }),
    )
}

/// A stage's turn: it goes out, waits out its delay, or asks the slot.
fn enter_stage(spec: &JobSpec, stage: usize, worst: Option<ResultCode>, now_ms: u64) -> Next {
    if stage >= spec.stages.len() {
        return done(JobEnd::earned(worst, now_ms));
    }
    // The rail cycle of a node with no front panel: the rail stays down
    // for the cycle's off delay before the second write goes out
    // (ADR 0004, "Nodes without a front panel").
    let delay = spec.command.stage_delay_ms(stage);
    if delay > 0 {
        return (
            JobState::Holding {
                stage,
                until_ms: now_ms.saturating_add(delay),
                worst,
            },
            None,
        );
    }
    let condition = spec.command.stage_condition(stage);
    if condition.is_always() {
        return send(spec, stage, worst, Cut::No);
    }
    if spec.place.is_none() {
        // Not a node id: nothing to look at and nothing to cut.
        return done(JobEnd::earned(worst, now_ms));
    }
    let window = match condition {
        StageCondition::HostStillDrawing => HOST_RUNNING_CONFIRM_MS + STAGE_WATCH_MS,
        _ => STAGE_WATCH_MS,
    };
    (
        JobState::Watching {
            stage,
            condition,
            after_ms: now_ms,
            until_ms: now_ms.saturating_add(window),
            above_since_ms: None,
            worst,
        },
        None,
    )
}

/// The last write of a stage has its result.
fn stage_over(spec: &JobSpec, stage: usize, worst: ResultCode, cut: Cut, now_ms: u64) -> Next {
    let next = stage + 1;
    if next < spec.stages.len() {
        // `force_off`'s cut stage follows the node-off sequence whatever
        // that answered: the verb promises the rail, not the plane's
        // opinion of it (ADR 0004, "`force_off` always ends with the
        // rail down").
        let condition = spec.command.stage_condition(next);
        if worst.is_ok() || condition.runs_after_failure() {
            // A conditional stage may never run at all, so the code the
            // sequence before it earned is kept: it is what the job
            // reports when the stage turns out not to be needed. An `ok`
            // loses to anything the stage itself reports.
            let keep = (!worst.is_ok() || !condition.is_always()).then_some(worst);
            return enter_stage(spec, next, keep, now_ms);
        }
    }
    // A rail-on verb is not done because the plane took its write: a
    // slot whose trip latch is set answers `ok` and stays dark. And one
    // that failed has only said that it failed; the slot knows why. The
    // other codes are reasons already.
    if spec.command.checks_latch()
        && spec.place.is_some()
        && matches!(worst, ResultCode::Ok | ResultCode::Failed)
    {
        return (
            JobState::CheckingLatch {
                since_ms: now_ms,
                until_ms: now_ms.saturating_add(STAGE_WATCH_MS),
                code: worst,
            },
            (!worst.is_ok()).then_some(JobAction::ReadSlot),
        );
    }
    done(JobEnd {
        rail_cut: cut == Cut::Sent,
        ..JobEnd::earned(Some(worst), now_ms)
    })
}

/// [`JobState::Watching`]: is the cut needed?
fn watch(spec: &JobSpec, state: JobState, event: JobEvent) -> Next {
    let JobState::Watching {
        stage,
        condition,
        after_ms,
        until_ms,
        above_since_ms,
        worst,
    } = state
    else {
        return (state, None);
    };
    let cut = || send(spec, stage, worst, Cut::Queued);
    match event {
        JobEvent::Summary(slot) if slot.at_ms > after_ms => {
            // The plane cuts the rail itself when the host's LED is
            // still lit after the hold; then there is nothing left to do.
            let skip = || done(JobEnd::earned(worst, slot.at_ms));
            match condition {
                StageCondition::RailStillUp if slot.enabled => cut(),
                // A dark LED on a rail that keeps drawing is a host
                // behind a front panel the plane cannot see. Every
                // reading has to agree: `off` is the graceful verb.
                StageCondition::HostStillDrawing if slot.enabled && slot.dark && slot.drawing => {
                    let since = above_since_ms.unwrap_or(slot.at_ms);
                    if slot.at_ms.saturating_sub(since) >= HOST_RUNNING_CONFIRM_MS {
                        return cut();
                    }
                    (
                        JobState::Watching {
                            stage,
                            condition,
                            after_ms,
                            until_ms,
                            above_since_ms: Some(since),
                            worst,
                        },
                        None,
                    )
                }
                _ => skip(),
            }
        }
        // Nobody answered: `force_off` cuts anyway, `off` leaves the
        // rail alone ([`StageCondition::cuts_when_unreadable`]).
        JobEvent::Tick { now_ms } if now_ms > until_ms => {
            if condition.cuts_when_unreadable() {
                cut()
            } else {
                done(JobEnd::earned(worst, now_ms))
            }
        }
        _ => (state, None),
    }
}

/// [`JobState::CheckingLatch`]: what came of the rail?
fn check(spec: &JobSpec, state: JobState, event: JobEvent) -> Next {
    let JobState::CheckingLatch {
        since_ms,
        until_ms,
        code,
    } = state
    else {
        return (state, None);
    };
    let (slot, full) = match event {
        JobEvent::Summary(slot) if slot.at_ms > since_ms => (slot, false),
        // Read after the result in the same poll is read after the
        // result.
        JobEvent::Slot(slot) if slot.at_ms >= since_ms && !code.is_ok() => (slot, true),
        // An unreadable slot is no proof of anything: what the plane
        // answered stands.
        JobEvent::Tick { now_ms } if now_ms > until_ms => {
            return done(JobEnd::earned(Some(code), now_ms));
        }
        _ => return (state, None),
    };
    if let Some(latch) = slot.latch {
        return done(JobEnd {
            latched: Some(latch),
            ..JobEnd::of(JobOutcome::Failed, Some(code), slot.at_ms)
        });
    }
    if code.is_ok() {
        return done(JobEnd::earned(Some(code), slot.at_ms));
    }
    if !full {
        // A failure without a latch: SUMMARY cannot say more.
        return (state, None);
    }
    done(JobEnd {
        // The flag is sticky on the plane, so it only counts for a verb
        // that waited for the light, on a rail that is up.
        no_host_light: spec.command.waits_for_light() && slot.enabled && slot.no_host_light,
        ..JobEnd::earned(Some(code), slot.at_ms)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hal::Switch;
    use crate::plane::{NodeCommand, NodeOptions, PlaneCommand};
    use granite_proto::Escalate;

    const T0: u64 = 1_000;

    fn spec(command: impl Into<Command>) -> JobSpec {
        JobSpec::new(1, command.into(), T0)
    }

    /// Every verb, with every option that changes its stages.
    fn verbs() -> Vec<JobSpec> {
        let bare = NodeOptions::DEFAULT.without_front_panel();
        let hold = NodeOptions {
            escalate: Escalate::HoldPwr,
            ..NodeOptions::DEFAULT
        };
        let node = 3;
        alloc::vec![
            spec(NodeCommand::on(node)),
            spec(NodeCommand::on(node).with_opts(bare)),
            spec(NodeCommand::off(node)),
            spec(NodeCommand::off(node).with_opts(hold)),
            spec(NodeCommand::off(node).with_opts(bare)),
            spec(NodeCommand::force_off(node)),
            spec(NodeCommand::force_off(node).with_opts(bare)),
            spec(NodeCommand::force_button_off(node)),
            spec(NodeCommand::force_power_off(node)),
            spec(NodeCommand::Reset { node }),
            spec(NodeCommand::cycle(node)),
            spec(NodeCommand::cycle(node).with_opts(bare)),
            spec(NodeCommand::Press {
                node,
                switch: Switch::Pwr,
                ms: 200
            }),
            spec(NodeCommand::on_all(alloc::vec![1, 2, 9])),
            spec(NodeCommand::on_all_of(alloc::vec![1, 2], Vec::new())),
            spec(NodeCommand::PowerOn { node }),
            spec(NodeCommand::PowerOff { node }),
            spec(NodeCommand::ClearLatch { node }),
            spec(PlaneCommand::UnitReset {
                address: 0x30,
                unit: 0
            }),
            spec(PlaneCommand::Reboot { address: 0x30 }),
        ]
    }

    const QUIET: SlotView = SlotView {
        at_ms: 0,
        enabled: false,
        dark: true,
        drawing: false,
        latch: None,
        no_host_light: false,
    };

    /// What can happen at `now`, the deadline and the ends aside.
    fn events(now: u64) -> Vec<JobEvent> {
        let mut out = alloc::vec![JobEvent::Tick { now_ms: now }];
        for stage in 0..2 {
            out.push(JobEvent::WriteSent { stage });
            for code in [
                ResultCode::Ok,
                ResultCode::Failed,
                ResultCode::Conflict,
                ResultCode::NotPresent,
            ] {
                out.push(JobEvent::WriteResult {
                    stage,
                    code,
                    now_ms: now,
                });
            }
        }
        let up = SlotView {
            at_ms: now,
            enabled: true,
            ..QUIET
        };
        for view in [
            SlotView {
                at_ms: now,
                ..QUIET
            },
            up,
            SlotView {
                drawing: true,
                ..up
            },
            SlotView {
                latch: Some(SlotLatch::Tripped),
                ..up
            },
            SlotView {
                no_host_light: true,
                ..up
            },
        ] {
            out.push(JobEvent::Summary(view));
            out.push(JobEvent::Slot(view));
        }
        out
    }

    /// Walk every state every verb can reach, and hold each of them to
    /// what is true of all jobs.
    #[test]
    fn every_verb_in_every_state_takes_every_event() {
        for spec in verbs() {
            let verb = spec.command.verb();
            let (first, _) = begin(&spec, Admission::Go, T0);
            let mut reached = alloc::vec![first];
            let mut edge = alloc::vec![first];
            let mut ends = 0;
            let mut now = T0;
            // Steps of 1.7 s: holds, watches and the confirm window all
            // end somewhere on the way, and none on a step.
            while !edge.is_empty() && now < T0 + 20_000 {
                now += 1_700;
                let mut next_edge = Vec::new();
                for state in edge {
                    for event in events(now) {
                        let (next, action) = step(&spec, state, event);
                        check_transition(&spec, state, event, next, action);
                        if next != state && !reached.contains(&next) {
                            reached.push(next);
                            next_edge.push(next);
                        }
                    }
                    // A state nothing happened in is still there later.
                    if !matches!(state, JobState::Done(_)) {
                        next_edge.push(state);
                    }
                }
                edge = next_edge;
            }
            for state in &reached {
                if let JobState::Done(end) = state {
                    ends += 1;
                    assert!(
                        !end.rail_cut || !spec.command.stage_condition(1).is_always(),
                        "{verb}: a verb with no cut stage cut the rail"
                    );
                }
                check_the_ways_out(&spec, *state);
            }
            assert!(ends > 0, "{verb} never ended");
        }
    }

    fn check_transition(
        spec: &JobSpec,
        from: JobState,
        event: JobEvent,
        to: JobState,
        action: Option<JobAction>,
    ) {
        let what = alloc::format!(
            "{} {from:?} {event:?} -> {to:?} {action:?}",
            spec.command.verb()
        );
        if matches!(from, JobState::Done(_)) {
            assert_eq!((to, action), (from, None), "Done was left: {what}");
            return;
        }
        assert_eq!(
            matches!(to, JobState::Done(_)),
            action == Some(JobAction::Finish),
            "an end is reported once: {what}"
        );
        match action {
            Some(JobAction::SendStage(n) | JobAction::Cut(n)) => {
                let JobState::Sending {
                    stage, outstanding, ..
                } = to
                else {
                    panic!("writes without waiting for them: {what}");
                };
                assert_eq!((stage, outstanding), (n, spec.stages[n].len()), "{what}");
                assert_eq!(
                    matches!(action, Some(JobAction::Cut(_))),
                    matches!(from, JobState::Watching { .. }),
                    "only a watch decides on a cut: {what}"
                );
            }
            Some(JobAction::ReadSlot) => {
                assert!(matches!(to, JobState::CheckingLatch { .. }), "{what}");
            }
            Some(JobAction::Finish) | None => {}
        }
        if let JobState::Done(end) = to {
            if end.latched.is_some() || end.no_host_light {
                assert_eq!(end.outcome, JobOutcome::Failed, "{what}");
            }
            assert!(!(end.latched.is_some() && end.no_host_light), "{what}");
            assert!(
                !end.no_host_light || spec.command.waits_for_light(),
                "{what}"
            );
        }
    }

    /// From every state a lost plane, a lost write and the deadline end
    /// the job; from `Done` nothing does.
    fn check_the_ways_out(spec: &JobSpec, state: JobState) {
        let late = spec.deadline_ms + 1;
        for (event, outcome) in [
            (JobEvent::PlaneLost { now_ms: late }, JobOutcome::LinkLost),
            (JobEvent::WriteLost { now_ms: late }, JobOutcome::LinkLost),
            (JobEvent::Tick { now_ms: late }, JobOutcome::TimedOut),
        ] {
            let (next, action) = step(spec, state, event);
            if matches!(state, JobState::Done(_)) {
                assert_eq!((next, action), (state, None));
                continue;
            }
            let JobState::Done(end) = next else {
                panic!("{state:?} survived {event:?}");
            };
            assert_eq!((end.outcome, end.code), (outcome, None));
            assert_eq!(
                end.rail_cut,
                matches!(state, JobState::Sending { cut: Cut::Sent, .. })
            );
            assert_eq!(action, Some(JobAction::Finish));
        }
    }

    #[test]
    fn a_job_that_is_not_let_in_ends_at_once() {
        let off = spec(NodeCommand::off(3));
        for (admission, outcome, code) in [
            (Admission::Absent, JobOutcome::Absent, None),
            (
                Admission::Conflict,
                JobOutcome::Failed,
                Some(ResultCode::Conflict),
            ),
            (Admission::AlreadyOff, JobOutcome::Done, None),
        ] {
            let (JobState::Done(end), Some(JobAction::Finish)) = begin(&off, admission, T0) else {
                panic!("{admission:?} did not end the job");
            };
            assert_eq!((end.outcome, end.code), (outcome, code));
            assert_eq!(end.already_off, admission == Admission::AlreadyOff);
            assert_eq!(end.at_ms, T0);
        }
    }

    /// The controller's own cycle, start to end.
    #[test]
    fn a_cycle_without_a_front_panel_holds_between_its_writes() {
        let bare = NodeOptions::DEFAULT.without_front_panel();
        let cycle = spec(NodeCommand::cycle(3).with_opts(bare));
        let (state, action) = begin(&cycle, Admission::Go, T0);
        assert_eq!(action, Some(JobAction::SendStage(0)));
        let ok = |stage, now_ms| JobEvent::WriteResult {
            stage,
            code: ResultCode::Ok,
            now_ms,
        };
        let (state, action) = step(&cycle, state, ok(0, T0 + 100));
        assert_eq!(action, None);
        assert!(cycle.still_needs(&state, 0x30), "the rail-on is to come");
        assert!(!cycle.still_needs(&state, 0x31));
        let (state, action) = step(&cycle, state, JobEvent::Tick { now_ms: T0 + 5_000 });
        assert_eq!(action, None, "5 s after the result, not the submit");
        let (state, action) = step(&cycle, state, JobEvent::Tick { now_ms: T0 + 5_100 });
        assert_eq!(action, Some(JobAction::SendStage(1)));
        // A late echo of the first stage does not end the second.
        let (state, action) = step(&cycle, state, ok(0, T0 + 5_200));
        assert_eq!(action, None);
        let (state, _) = step(&cycle, state, ok(1, T0 + 5_300));
        assert!(matches!(state, JobState::CheckingLatch { .. }));
    }
}
