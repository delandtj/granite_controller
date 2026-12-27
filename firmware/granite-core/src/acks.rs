//! The acks a transport still owes, one state machine per command.
//!
//! A command that becomes a job is answered twice: the dispatcher says
//! `accepted`, and later an event says how it ended. The two travel on
//! different channels, so they can be read in either order: a very short
//! job is over before the transport has looked at its `accepted`.
//!
//! ```text
//!             Reply(accepted)            End
//! AwaitReply ----------------> Completion ---> ack
//!     | End: kept as `early`
//!     | Reply(accepted) with `early` set ---> ack
//!     | Reply(anything else), Gone, deadline ---> ack
//! ```
//!
//! [`step`] is the whole of it. [`AckBook`] holds one entry per command
//! and finds the entry an event belongs to. Nothing here does I/O: the
//! caller publishes the replies it is given.

use alloc::string::String;
use alloc::vec::Vec;

use crate::msg::{Command, CommandKind, End, EventKind, Outcome, Reply};
use crate::plane::JobId;

/// Where one owed ack is.
#[derive(Debug, Clone, PartialEq)]
pub enum AckStage {
    /// The dispatcher has not answered yet.
    AwaitReply {
        /// Give up at this time \[ms\].
        until_ms: u64,
        /// The end of the job, when it was read before the `accepted`
        /// that announces it.
        early: Option<Reply>,
    },
    /// Accepted; waiting for the event that says how it ended.
    AwaitCompletion {
        /// Give up at this time \[ms\].
        until_ms: u64,
        /// The plane job of the `accepted` reply, which the final ack
        /// carries too.
        job: Option<JobId>,
    },
}

/// What can happen to an owed ack.
#[derive(Debug, Clone, PartialEq)]
pub enum AckEvent {
    /// The dispatcher answered.
    Reply(Reply),
    /// The dispatcher dropped the reply channel without an answer.
    Gone,
    /// The event bus said how the command ended.
    End(Reply),
    /// Time passed.
    Tick,
}

/// What `accepted` means for a verb.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnAccepted {
    /// Not the end: an event follows, within this long \[ms\].
    Wait(u64),
    /// The last word there is, because the board restarts: the ack says
    /// `rebooting`.
    Rebooting,
    /// The ack itself: the work is handed to a worker that reports
    /// through events of its own (the switch verbs, a probe scan).
    Final,
}

impl OnAccepted {
    /// The rule for one verb. `job_ms` is how long a plane job of this
    /// command may take ([`crate::dispatch::ack_timeout_ms`]), `ota_ms`
    /// how long a firmware pull may.
    pub const fn of(action: CommandKind, job_ms: u64, ota_ms: u64) -> Self {
        match action {
            CommandKind::Reboot | CommandKind::FactoryReset => OnAccepted::Rebooting,
            CommandKind::ProbeScan => OnAccepted::Final,
            _ if action.is_switch_verb() => OnAccepted::Final,
            CommandKind::Ota => OnAccepted::Wait(ota_ms),
            _ => OnAccepted::Wait(job_ms),
        }
    }
}

/// What one step decided.
#[derive(Debug, Clone, PartialEq)]
pub enum AckStep {
    /// Still owed.
    Keep(AckStage),
    /// Publish this and forget the command.
    Done(Reply),
}

/// One step of one owed ack.
pub fn step(stage: AckStage, event: AckEvent, id: &str, rule: OnAccepted, now_ms: u64) -> AckStep {
    match (stage, event) {
        (AckStage::AwaitReply { early, .. }, AckEvent::Reply(reply)) => {
            if !(reply.ok && reply.outcome == Outcome::Accepted) {
                return AckStep::Done(reply);
            }
            match (rule, early) {
                (OnAccepted::Rebooting, _) => AckStep::Done(Reply::ok(id, "rebooting")),
                (OnAccepted::Final, _) => AckStep::Done(reply),
                (OnAccepted::Wait(_), Some(end)) => AckStep::Done(with_job(end, reply.job)),
                (OnAccepted::Wait(ms), None) => AckStep::Keep(AckStage::AwaitCompletion {
                    until_ms: now_ms.saturating_add(ms),
                    job: reply.job,
                }),
            }
        }
        (AckStage::AwaitReply { .. }, AckEvent::Gone) => {
            AckStep::Done(Reply::err(id, "the controller task dropped the command"))
        }
        (AckStage::AwaitReply { until_ms, .. }, AckEvent::End(end)) => {
            AckStep::Keep(AckStage::AwaitReply {
                until_ms,
                early: Some(end),
            })
        }
        (AckStage::AwaitReply { until_ms, early }, AckEvent::Tick) if now_ms >= until_ms => {
            AckStep::Done(early.unwrap_or_else(|| {
                Reply::err(id, "the controller task did not answer in time")
            }))
        }
        (AckStage::AwaitCompletion { job, .. }, AckEvent::End(end)) => {
            AckStep::Done(with_job(end, job))
        }
        (AckStage::AwaitCompletion { until_ms, job }, AckEvent::Tick) if now_ms >= until_ms => {
            AckStep::Done(with_job(
                Reply::err(id, "the action did not finish in time"),
                job,
            ))
        }
        // A tick before the deadline, or a second answer from a channel
        // that already gave one.
        (stage, _) => AckStep::Keep(stage),
    }
}

/// The final ack carries the job its `accepted` did (ADR 0004 decision
/// 6), so a client can match the two without the command id.
fn with_job(reply: Reply, job: Option<JobId>) -> Reply {
    match job {
        Some(job) => reply.with_job(job),
        None => reply,
    }
}

/// The final ack an `action_done` or `action_failed` event carries; the
/// command id is in it. `None` for every other event. The one mapping
/// both the MQTT ack and the HTTP `?wait=1` use.
pub fn end_of_action(kind: &EventKind) -> Option<Reply> {
    let (reply, outcome, code, latch, hard_cut, rail_cut) = match kind {
        EventKind::ActionDone {
            id,
            result,
            outcome,
            code,
            latch,
            hard_cut,
            rail_cut,
            ..
        } => (
            Reply::ok(id.as_str(), result.as_str()),
            outcome,
            code,
            latch,
            hard_cut,
            rail_cut,
        ),
        // A failed job carries the cut flags too: a `force_off` with
        // escalation `none` ends `failed` with the rail down, and the
        // ack is the only place the operator sees it (ADR 0004,
        // "`force_off` always ends with the rail down").
        EventKind::ActionFailed {
            id,
            error,
            outcome,
            code,
            latch,
            hard_cut,
            rail_cut,
            ..
        } => (
            Reply::err(id.as_str(), error.as_str()),
            outcome,
            code,
            latch,
            hard_cut,
            rail_cut,
        ),
        _ => return None,
    };
    Some(
        reply
            .with_end(End {
                outcome: *outcome,
                code: *code,
                latch: *latch,
            })
            .with_hard_cut(*hard_cut)
            .with_rail_cut(*rail_cut),
    )
}

/// What the dispatcher's reply channel had to say.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// Nothing yet.
    Empty,
    /// The reply.
    Reply(Reply),
    /// The channel is closed.
    Gone,
}

struct Entry<S> {
    id: String,
    action: CommandKind,
    rule: OnAccepted,
    stage: AckStage,
    source: S,
}

/// Every ack one transport owes. `S` is where the dispatcher's reply
/// comes from: a channel on the board, anything in a test.
pub struct AckBook<S> {
    entries: Vec<Entry<S>>,
}

impl<S> Default for AckBook<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S> AckBook<S> {
    /// Nothing owed.
    pub const fn new() -> Self {
        AckBook {
            entries: Vec::new(),
        }
    }

    /// How many acks are owed.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// True when none is.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// A command went to the dispatcher, which has `reply_ms` to answer.
    pub fn open(&mut self, cmd: &Command, rule: OnAccepted, reply_ms: u64, source: S, now_ms: u64) {
        self.entries.push(Entry {
            id: cmd.id.clone(),
            action: cmd.action,
            rule,
            stage: AckStage::AwaitReply {
                until_ms: now_ms.saturating_add(reply_ms),
                early: None,
            },
            source,
        });
    }

    /// Look at the reply channels and the deadlines. Gives back the acks
    /// to publish.
    pub fn poll(&mut self, now_ms: u64, mut read: impl FnMut(&S) -> Answer) -> Vec<Reply> {
        let mut out = Vec::new();
        let mut at = 0;
        while at < self.entries.len() {
            let event = match self.entries[at].stage {
                AckStage::AwaitReply { .. } => match read(&self.entries[at].source) {
                    Answer::Empty => AckEvent::Tick,
                    Answer::Reply(reply) => AckEvent::Reply(reply),
                    Answer::Gone => AckEvent::Gone,
                },
                AckStage::AwaitCompletion { .. } => AckEvent::Tick,
            };
            match self.step_at(at, event, now_ms) {
                Some(reply) => out.push(reply),
                None => at += 1,
            }
        }
        out
    }

    /// One event from the bus. Gives back the ack it completes, if any.
    ///
    /// An `ota` end carries no command id, and only one pull runs at a
    /// time: it belongs to the oldest `ota` command still open. A pull
    /// that is refused because another one runs reports with
    /// `action_failed` on its own id, so it never ends the running one.
    pub fn event(&mut self, kind: &EventKind, now_ms: u64) -> Option<Reply> {
        let (at, end) = match kind {
            EventKind::Ota { phase, detail, .. } => {
                let verified = phase == "verified";
                if !verified && phase != "failed" {
                    return None;
                }
                let at = self.oldest(|e| e.action == CommandKind::Ota)?;
                let id = self.entries[at].id.as_str();
                let end = if verified {
                    Reply::ok(id, "verified, rebooting into the new image")
                } else {
                    Reply::err(id, detail.as_deref().unwrap_or("ota failed"))
                };
                (at, end)
            }
            _ => {
                let end = end_of_action(kind)?;
                (self.oldest(|e| e.id == end.id)?, end)
            }
        };
        self.step_at(at, AckEvent::End(end), now_ms)
    }

    /// The oldest matching entry that has not got its end yet.
    fn oldest(&self, wanted: impl Fn(&Entry<S>) -> bool) -> Option<usize> {
        self.entries.iter().position(|e| {
            wanted(e) && !matches!(e.stage, AckStage::AwaitReply { early: Some(_), .. })
        })
    }

    /// Step one entry; it leaves the book when its ack is due.
    fn step_at(&mut self, at: usize, event: AckEvent, now_ms: u64) -> Option<Reply> {
        let entry = &mut self.entries[at];
        let stage = core::mem::replace(
            &mut entry.stage,
            AckStage::AwaitCompletion {
                until_ms: 0,
                job: None,
            },
        );
        match step(stage, event, &entry.id, entry.rule, now_ms) {
            AckStep::Keep(stage) => {
                entry.stage = stage;
                None
            }
            AckStep::Done(reply) => {
                self.entries.remove(at);
                Some(reply)
            }
        }
    }
}
