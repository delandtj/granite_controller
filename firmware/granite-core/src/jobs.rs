//! The plane jobs a command produced, and the acks that follow them.
//!
//! A command does not finish when the dispatcher returns: it becomes a
//! plane job and the reply says `accepted` (ADR 0004 decision 6). The
//! plane reports the result some time later, and the MQTT ack and the
//! HTTP job result have to find the command id again. That bookkeeping
//! is the same on the board and in the simulator, so it lives here
//! rather than twice in the two transports:
//!
//! - [`JobLog::note`] when [`crate::dispatch::dispatch`] submits a job.
//! - [`JobLog::finish`] for every [`FinishedJob`] the plane client
//!   drains: it gives back the ack to publish and the event to log.
//! - [`JobLog::apply`] copies the last job of each node into the
//!   snapshot, which is what a dashboard polls.
//!
//! One command can become several plane jobs: a node verb on target
//! `all` is one job per present node, the way the same verb on one node
//! would be (ADR 0004 decision 4, "the rev C verbs keep their names and
//! their meaning"). The log keeps one entry per *command*, so the ack
//! goes out once, when the last of its jobs has reported, and carries
//! the worst outcome of the group. Each node's own job still writes that
//! node's `last_job` record.

use alloc::collections::BTreeMap;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use crate::msg::{Code, CommandKind, End, EventKind, Latch, Outcome, Reply};
use crate::node::LastJob;
use crate::observed::Observed;
use crate::plane::{FinishedJob, JobId, JobOutcome};
use crate::{NodeId, Target};

/// Jobs the log remembers at once.
///
/// One per node is the worst an operator can produce by hand; the limit
/// is there so a client that submits and never reads cannot grow the
/// log without bound. The oldest entry is dropped first, and a job whose
/// entry is gone still finishes - it just finishes without an ack.
pub const MAX_PENDING: usize = crate::MAX_NODES;

/// Last jobs the log keeps per node. One per node id.
pub const MAX_LAST: usize = crate::MAX_NODES;

/// Finished commands the log remembers for `GET /api/v1/jobs/<id>`.
///
/// A client polls its command soon after it submitted it; sixteen covers
/// a verb on every node of two planes with room to spare. The oldest is
/// dropped first, and a forgotten command answers 404.
pub const MAX_DONE: usize = 16;

/// One command as `GET /api/v1/jobs/<id>` reports it: running, or how it
/// ended (the same fields as its final ack).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JobRecord {
    /// The command id.
    pub id: String,
    /// `pending` or `done`.
    pub state: &'static str,
    /// The verb.
    pub verb: String,
    /// What it acts on.
    pub target: Target,
    /// The nodes it acts on.
    pub nodes: Vec<NodeId>,
    /// The first plane job it became (what its acks carry).
    pub job: JobId,
    /// When it was accepted \[ms\].
    pub started_ms: u64,
    /// When it finished \[ms\].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<u64>,
    /// Whether it succeeded, once done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ok: Option<bool>,
    /// The final result text, once done and ok.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    /// The error text, once done and failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// How it ended, typed, once `state` is `done`
    /// (ADR 0009 component 5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    /// Why, when there is a reason to name. Never set for a group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
    /// Which latch, present exactly when `code` is `latched`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latch: Option<Latch>,
    /// How many plane jobs this command became, for a command over more
    /// than one node. Absent for a single node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u16>,
    /// How many of those did not end `done`. Absent for a single node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed_count: Option<u16>,
    /// As the final ack's `hard_cut`.
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    pub hard_cut: bool,
    /// As the final ack's `rail_cut`.
    #[serde(skip_serializing_if = "core::ops::Not::not")]
    pub rail_cut: bool,
}

impl JobRecord {
    fn pending(p: &PendingJob) -> Self {
        JobRecord {
            id: p.command_id.clone(),
            state: "pending",
            verb: String::from(p.verb.as_str()),
            target: p.target,
            nodes: p.nodes.clone(),
            job: p.job(),
            started_ms: p.submitted_ms,
            finished_ms: None,
            ok: None,
            result: None,
            error: None,
            outcome: None,
            code: None,
            latch: None,
            total: None,
            failed_count: None,
            hard_cut: false,
            rail_cut: p.rail_cut,
        }
    }
}

/// One plane job a command became, as [`crate::dispatch::dispatch`]
/// submitted it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmittedJob {
    /// The plane job id.
    pub job: JobId,
    /// The nodes that job acts on: one for a node verb, the whole set
    /// for `on_all`, none for a plane or unit verb.
    pub nodes: Vec<NodeId>,
}

impl SubmittedJob {
    /// One job over one set of nodes.
    pub fn new(job: JobId, nodes: Vec<NodeId>) -> Self {
        SubmittedJob { job, nodes }
    }
}

/// A command that is waiting for its plane jobs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingJob {
    /// The plane jobs it became, in submission order. One for a single
    /// node, one per present node for a verb on `all`.
    pub jobs: Vec<SubmittedJob>,
    /// The command id the client chose.
    pub command_id: String,
    /// The verb.
    pub verb: CommandKind,
    /// What it acts on.
    pub target: Target,
    /// The nodes it acts on, as the dispatcher resolved them.
    pub nodes: Vec<NodeId>,
    /// When it was accepted \[ms\].
    pub submitted_ms: u64,
    /// The jobs that have reported, with how they ended.
    pub finished: Vec<(JobId, JobOutcome)>,
    /// Any job of this command had its rail cut by the controller
    /// ([`FinishedJob::rail_cut`]): a `force_off` on `all` says so once
    /// for the group, however many of its nodes needed the cut.
    pub rail_cut: bool,
}

impl PendingJob {
    /// The job id the acks carry: the first of the group.
    pub fn job(&self) -> JobId {
        self.jobs.first().map_or(0, |j| j.job)
    }

    /// True when every job of this command has reported.
    pub fn is_complete(&self) -> bool {
        self.finished.len() >= self.jobs.len()
    }

    /// True when this job id belongs to the command.
    pub fn holds(&self, job: JobId) -> bool {
        self.jobs.iter().any(|j| j.job == job)
    }
}

/// A job that ended, with everything the transports have to publish.
#[derive(Debug, Clone, PartialEq)]
pub struct JobDone {
    /// The command that asked for it, once every job of it has reported
    /// (and `None` for a job the log no longer remembers).
    pub pending: Option<PendingJob>,
    /// The ack to publish on `.../ack/<id>` or to return from `?wait=1`.
    /// `None` while other jobs of the same command are still running.
    pub reply: Option<Reply>,
    /// The event to publish on `.../event`, on the same condition as
    /// the ack.
    pub event: Option<EventKind>,
    /// How this one job ended.
    pub outcome: JobOutcome,
}

/// The pending jobs and the last job of every node.
#[derive(Debug, Clone, Default)]
pub struct JobLog {
    pending: VecDeque<PendingJob>,
    last: BTreeMap<NodeId, LastJob>,
    done: VecDeque<JobRecord>,
}

impl JobLog {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// Record the jobs one command was submitted as.
    pub fn note(
        &mut self,
        command_id: &str,
        verb: CommandKind,
        target: Target,
        jobs: &[SubmittedJob],
        now_ms: u64,
    ) {
        while self.pending.len() >= MAX_PENDING {
            self.pending.pop_front();
        }
        let mut nodes: Vec<NodeId> = Vec::new();
        for submitted in jobs {
            for node in &submitted.nodes {
                if !nodes.contains(node) {
                    nodes.push(*node);
                }
                self.note_last(
                    *node,
                    LastJob {
                        id: String::from(command_id),
                        job: submitted.job,
                        verb: String::from(verb.as_str()),
                        started_ms: now_ms,
                        finished_ms: None,
                        result: None,
                        outcome: None,
                        code: None,
                        latch: None,
                    },
                );
            }
        }
        nodes.sort_unstable();
        self.pending.push_back(PendingJob {
            jobs: jobs.to_vec(),
            command_id: String::from(command_id),
            verb,
            target,
            nodes,
            submitted_ms: now_ms,
            finished: Vec::new(),
            rail_cut: false,
        });
    }

    /// Take the pending entry that holds a job, if there is one.
    pub fn take(&mut self, job: JobId) -> Option<PendingJob> {
        let at = self.pending.iter().position(|p| p.holds(job))?;
        self.pending.remove(at)
    }

    /// The pending entry that holds a job.
    pub fn pending(&self, job: JobId) -> Option<&PendingJob> {
        self.pending.iter().find(|p| p.holds(job))
    }

    /// The first job a command id is waiting for, if it is waiting for
    /// one: the id its acks carry.
    pub fn job_of(&self, command_id: &str) -> Option<JobId> {
        self.pending
            .iter()
            .find(|p| p.command_id == command_id)
            .map(PendingJob::job)
    }

    /// How many jobs are waiting.
    pub fn len(&self) -> usize {
        self.pending.len()
    }

    /// True when nothing is waiting.
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Fold a finished job into the log: the per-node record always, and
    /// the ack and the event once every job of its command has reported.
    pub fn finish(&mut self, finished: &FinishedJob, now_ms: u64) -> JobDone {
        // The entry stays in the log while other jobs of the same
        // command are still running; only the last one takes it out.
        let at = self.pending.iter().position(|p| p.holds(finished.id));
        if let Some(at) = at {
            self.pending[at]
                .finished
                .push((finished.id, finished.outcome));
            // One node of a group needing the cut is enough for the
            // group's ack to say so.
            self.pending[at].rail_cut |= finished.rail_cut;
        }
        // Copied out of the entry: the per-node records below need the
        // log mutably.
        let entry: Option<(String, CommandKind, Vec<NodeId>, bool)> = at.map(|at| {
            let p = &self.pending[at];
            (
                p.command_id.clone(),
                p.verb,
                p.nodes.clone(),
                p.is_complete(),
            )
        });
        let verb = entry.as_ref().map(|e| e.1).or_else(|| {
            // A job the log has forgotten (or one the client submitted
            // itself, like the intended-OFF re-apply): the command's own
            // verb name still identifies it.
            CommandKind::from_str_opt(finished.command.verb())
        });
        let command_id = entry
            .as_ref()
            .map(|e| e.0.clone())
            .unwrap_or_else(|| alloc::format!("job-{}", finished.id));
        // How this one job ended, typed (ADR 0009 components 1 to 3).
        // A rail-on verb whose slot ended latched names the latch: the
        // plane's own result was `ok` and would read "failed: ok"
        // otherwise (ADR 0004, "As built").
        //
        // The per-node record's end carries `already` and nothing else:
        // a hard cut is the ack's and the job record's to report, where
        // the text says so too (see `ack_end` below).
        let node_end = match (finished.latched, finished.code) {
            (Some(latch), _) => End::latched(Latch::from(latch)),
            _ if finished.no_host_light => End::coded(Outcome::Failed, Code::NoHostLight),
            (None, code) if !finished.outcome.is_ok() => End {
                outcome: finished.outcome.into(),
                code: code.map(Code::from),
                latch: None,
            },
            _ if finished.already_off => End::coded(Outcome::Done, Code::Already),
            _ => End::of(finished.outcome.into()),
        };
        // One renderer for every text (ADR 0009 component 7).
        let result = node_end.text();
        // This job's own nodes, so a fan-out writes one record per node
        // as each of its jobs reports.
        let mut nodes: Vec<NodeId> = finished.command.nodes();
        if nodes.is_empty() {
            nodes = entry.as_ref().map(|e| e.2.clone()).unwrap_or_default();
        }
        for node in &nodes {
            // Only this command's own record is finished in place. A job
            // of another command (or one the client submitted itself,
            // like the intended-OFF re-apply) writes a record of its own,
            // so a caller's id never ends up next to a job number and an
            // outcome that are not its own. A record of another command
            // that is still running is left alone.
            let existing = self.last.get(node);
            if existing.is_some_and(|r| r.id != command_id && r.result.is_none()) {
                continue;
            }
            let mut record = existing
                .filter(|r| r.id == command_id)
                .cloned()
                .unwrap_or(LastJob {
                    id: command_id.clone(),
                    job: finished.id,
                    verb: String::from(finished.command.verb()),
                    started_ms: finished.submitted_ms,
                    finished_ms: None,
                    result: None,
                    outcome: None,
                    code: None,
                    latch: None,
                });
            record.job = finished.id;
            record.finished_ms = Some(now_ms);
            record.result = Some(result.clone());
            record.outcome = Some(node_end.outcome);
            record.code = node_end.code;
            record.latch = node_end.latch;
            self.note_last(*node, record);
        }
        let complete = entry.as_ref().is_none_or(|e| e.3);
        if !complete {
            return JobDone {
                pending: None,
                reply: None,
                event: None,
                outcome: finished.outcome,
            };
        }
        let pending = at.and_then(|at| self.pending.remove(at));
        let action = verb.unwrap_or(CommandKind::On);
        // One ack per command: the worst outcome of its jobs, and the
        // node only when the command named exactly one.
        let (outcome, failures, total) = group_outcome(pending.as_ref(), finished);
        let node = match pending.as_ref() {
            Some(p) if p.jobs.len() > 1 => None,
            _ => nodes.first().copied(),
        };
        let job = pending.as_ref().map_or(finished.id, PendingJob::job);
        // A verb that took the host's power away without a shutdown says
        // so, in the flag, in the code and in words (ADR 0004, "Nodes
        // without a front panel"; ADR 0009 component 2). A group keeps
        // its count as its text and carries no code at all; the flag
        // still records what happened.
        let hard_cut = finished.took_power();
        // What the ack, the event and the job record report. A group is
        // the worst outcome of its jobs with the counts beside it and no
        // code (ADR 0009 component 5); a single job is its own end, with
        // `hard_cut` taking the code where the verb cut the rail and the
        // job still ended well - a failed one keeps the reason it has.
        let ack_end = if total > 1 {
            End::of(Outcome::from(outcome))
        } else if hard_cut && outcome.is_ok() {
            End::coded(Outcome::Done, Code::HardCut)
        } else {
            node_end
        };
        let (total_u16, failed_u16) = (count(total), count(failures));
        let text = ack_end.rendered(total_u16, failed_u16).to_string();
        // The controller cut a rail to finish the verb (ADR 0004,
        // "`force_off` always ends with the rail down"). A group reports
        // it when any of its jobs needed it.
        let rail_cut = finished.rail_cut || pending.as_ref().is_some_and(|p| p.rail_cut);
        let reply = Reply::of_group(&command_id, ack_end, total_u16, failed_u16)
            .with_job(job)
            .with_hard_cut(hard_cut)
            .with_rail_cut(rail_cut);
        let event = if outcome.is_ok() {
            EventKind::ActionDone {
                id: command_id.clone(),
                node,
                action,
                result: text,
                outcome: ack_end.outcome,
                code: ack_end.code,
                latch: ack_end.latch,
                hard_cut,
                rail_cut,
            }
        } else {
            EventKind::ActionFailed {
                id: command_id.clone(),
                node,
                action,
                error: text,
                outcome: ack_end.outcome,
                code: ack_end.code,
                latch: ack_end.latch,
                hard_cut,
                rail_cut,
            }
        };
        if let Some(p) = pending.as_ref() {
            while self.done.len() >= MAX_DONE {
                self.done.pop_front();
            }
            let mut record = JobRecord::pending(p);
            record.state = "done";
            record.finished_ms = Some(now_ms);
            record.ok = Some(reply.ok);
            record.result = reply.result.clone();
            record.error = reply.error.clone();
            record.outcome = Some(reply.outcome);
            record.code = reply.code;
            record.latch = reply.latch;
            record.total = reply.total;
            record.failed_count = reply.failed_count;
            record.hard_cut = reply.hard_cut;
            record.rail_cut = reply.rail_cut;
            self.done.push_back(record);
        }
        JobDone {
            pending,
            reply: Some(reply),
            event: Some(event),
            outcome,
        }
    }

    /// The last job of one node.
    pub fn last(&self, node: NodeId) -> Option<&LastJob> {
        self.last.get(&node)
    }

    /// A command by id: still running, or among the last [`MAX_DONE`]
    /// that finished.
    pub fn record(&self, command_id: &str) -> Option<JobRecord> {
        if let Some(p) = self.pending.iter().find(|p| p.command_id == command_id) {
            return Some(JobRecord::pending(p));
        }
        self.done.iter().rev().find(|r| r.id == command_id).cloned()
    }

    /// Every command the log can answer for, running ones first.
    pub fn records(&self) -> Vec<JobRecord> {
        let mut out: Vec<JobRecord> = self.pending.iter().map(JobRecord::pending).collect();
        out.extend(self.done.iter().rev().cloned());
        out
    }

    /// Copy the per-node records into a snapshot, and the commands for
    /// `GET /api/v1/jobs/<id>`.
    pub fn apply(&self, observed: &mut Observed) {
        observed.jobs = self.records();
        for node in observed.nodes.iter_mut() {
            if let Some(record) = self.last.get(&node.node) {
                node.last_job = Some(record.clone());
            }
        }
    }

    fn note_last(&mut self, node: NodeId, record: LastJob) {
        if self.last.len() >= MAX_LAST
            && !self.last.contains_key(&node)
            && let Some(oldest) = self
                .last
                .iter()
                .min_by_key(|(_, r)| r.started_ms)
                .map(|(id, _)| *id)
        {
            self.last.remove(&oldest);
        }
        self.last.insert(node, record);
    }
}

/// What one ack reports for a command's jobs: the worst outcome, how
/// many of them failed and how many there were.
///
/// A command that became one job reports that job, exactly as before the
/// fan-out existed. A command over `all` reports the group.
fn group_outcome(
    pending: Option<&PendingJob>,
    finished: &FinishedJob,
) -> (JobOutcome, usize, usize) {
    let Some(p) = pending else {
        return (finished.outcome, usize::from(!finished.outcome.is_ok()), 1);
    };
    let total = p.jobs.len().max(1);
    let failures = p.finished.iter().filter(|(_, o)| !o.is_ok()).count();
    let worst = p
        .finished
        .iter()
        .map(|(_, o)| *o)
        .max_by_key(|o| outcome_rank(*o))
        .unwrap_or(finished.outcome);
    (worst, failures, total)
}

/// How bad an outcome is, so a group of jobs can be answered with one:
/// a timeout says least about what happened, a success most.
const fn outcome_rank(outcome: JobOutcome) -> u8 {
    match outcome {
        JobOutcome::Done => 0,
        JobOutcome::Absent => 1,
        JobOutcome::Failed => 2,
        JobOutcome::LinkLost => 3,
        JobOutcome::TimedOut => 4,
    }
}

/// A job count as the payload carries it. More than 64 jobs cannot
/// exist (one per node), so the cast never loses anything.
fn count(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

/// The lowercase name of a plane result code, for an ack's error text.
pub const fn result_code_name(code: granite_proto::ResultCode) -> &'static str {
    use granite_proto::ResultCode as R;
    match code {
        R::Ok => "ok",
        R::Accepted => "accepted",
        R::Busy => "busy",
        R::BadArgument => "bad_argument",
        R::Conflict => "conflict",
        R::NotPresent => "not_present",
        R::UnknownTag => "unknown_tag",
        R::Refused => "refused",
        R::Failed => "failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plane::{Command as PlaneJobCommand, NodeCommand};

    fn finished(id: JobId, outcome: JobOutcome) -> FinishedJob {
        finished_on(id, 3, outcome)
    }

    fn finished_on(id: JobId, node: NodeId, outcome: JobOutcome) -> FinishedJob {
        FinishedJob {
            id,
            command: PlaneJobCommand::Node(NodeCommand::on(node)),
            outcome,
            code: None,
            submitted_ms: 100,
            finished_ms: 500,
            rail_cut: false,
            latched: None,
            no_host_light: false,
            already_off: false,
        }
    }

    fn one(job: JobId, node: NodeId) -> Vec<SubmittedJob> {
        alloc::vec![SubmittedJob::new(job, alloc::vec![node])]
    }

    #[test]
    fn an_ack_finds_its_command_again() {
        let mut log = JobLog::new();
        log.note("c-1", CommandKind::On, Target::Node(3), &one(7, 3), 100);
        assert_eq!(log.job_of("c-1"), Some(7));
        assert_eq!(log.len(), 1);
        assert_eq!(log.last(3).and_then(|r| r.result.clone()), None);

        let done = log.finish(&finished(7, JobOutcome::Done), 500);
        let reply = done.reply.expect("the command is finished");
        assert_eq!(reply.id, "c-1");
        assert_eq!(reply.job, Some(7));
        assert!(reply.ok);
        assert!(log.is_empty());
        let record = log.last(3).expect("a last job");
        assert_eq!(record.finished_ms, Some(500));
        assert_eq!(record.result.as_deref(), Some("done"));
        assert!(matches!(done.event, Some(EventKind::ActionDone { .. })));
    }

    #[test]
    fn a_job_nobody_waits_for_still_finishes() {
        let mut log = JobLog::new();
        let done = log.finish(&finished(9, JobOutcome::Absent), 500);
        assert!(done.pending.is_none());
        let reply = done.reply.expect("an ack all the same");
        assert_eq!(reply.id, "job-9");
        assert!(!reply.ok);
        assert!(matches!(done.event, Some(EventKind::ActionFailed { .. })));
        // The command itself names the node, so the record is still
        // written.
        assert!(log.last(3).is_some());
    }

    #[test]
    fn a_fan_out_is_one_entry_and_one_ack() {
        let mut log = JobLog::new();
        let jobs = alloc::vec![
            SubmittedJob::new(1, alloc::vec![1]),
            SubmittedJob::new(2, alloc::vec![2]),
            SubmittedJob::new(3, alloc::vec![3]),
        ];
        log.note("c-all", CommandKind::ForceOff, Target::All, &jobs, 100);
        assert_eq!(log.len(), 1, "one entry per command, not per job");
        assert_eq!(log.job_of("c-all"), Some(1));
        assert!(log.pending(3).is_some(), "every job finds the entry");

        // The first two report: no ack yet, but their nodes have their
        // records.
        let first = log.finish(&finished_on(1, 1, JobOutcome::Done), 200);
        assert!(first.reply.is_none() && first.event.is_none());
        assert_eq!(log.last(1).and_then(|r| r.result.clone()).as_deref(), Some("done"));
        assert!(
            log.finish(&finished_on(2, 2, JobOutcome::Failed), 300)
                .reply
                .is_none()
        );
        assert_eq!(log.len(), 1, "the entry waits for the last job");

        // The last one closes the command.
        let last = log.finish(&finished_on(3, 3, JobOutcome::Done), 400);
        let reply = last.reply.expect("the group is finished");
        assert_eq!(reply.id, "c-all");
        assert_eq!(reply.job, Some(1), "the group's first job id");
        assert!(!reply.ok, "one of the three failed");
        assert_eq!(reply.error.as_deref(), Some("1 of 3 failed: failed"));
        assert_eq!(last.outcome, JobOutcome::Failed);
        assert!(log.is_empty());
        match last.event {
            Some(EventKind::ActionFailed { node, .. }) => {
                assert_eq!(node, None, "a group names no single node")
            }
            other => panic!("expected action_failed, got {other:?}"),
        }
    }

    /// A rail-on verb whose slot ended latched names the latch, in the
    /// ack, the event and the node's own record - and not the plane's
    /// `ok`, which is what the write earned and not what the rail did
    /// (ADR 0004, "As built").
    #[test]
    fn a_latched_slot_is_reported_under_the_latchs_name() {
        use crate::plane::SlotLatch;

        let mut log = JobLog::new();
        log.note("c-on", CommandKind::On, Target::Node(3), &one(9, 3), 100);
        let latched = FinishedJob {
            outcome: JobOutcome::Failed,
            code: Some(granite_proto::ResultCode::Ok),
            latched: Some(SlotLatch::Tripped),
            ..finished(9, JobOutcome::Failed)
        };
        let done = log.finish(&latched, 500);
        let reply = done.reply.expect("the command is finished");
        assert!(!reply.ok);
        assert_eq!(reply.error.as_deref(), Some("slot latched: tripped"));
        match done.event {
            Some(EventKind::ActionFailed { error, .. }) => {
                assert_eq!(error, "slot latched: tripped");
            }
            other => panic!("expected action_failed, got {other:?}"),
        }
        assert_eq!(
            log.last(3).and_then(|r| r.result.clone()).as_deref(),
            Some("slot latched: tripped")
        );
    }

    /// A verb on a node with no front panel took the host's power away
    /// without a shutdown, and the ack, the HTTP job result and the
    /// event all say so (ADR 0004, "Nodes without a front panel").
    #[test]
    fn a_hard_cut_is_reported_as_one() {
        use crate::plane::{HARD_CUT_TEXT, NodeOptions};

        let mut log = JobLog::new();
        log.note("c-cut", CommandKind::Off, Target::Node(3), &one(7, 3), 100);
        let cut = FinishedJob {
            command: PlaneJobCommand::Node(
                NodeCommand::off(3).with_opts(NodeOptions::DEFAULT.without_front_panel()),
            ),
            ..finished(7, JobOutcome::Done)
        };
        let done = log.finish(&cut, 500);
        let reply = done.reply.expect("the command is finished");
        assert!(reply.ok);
        assert!(reply.hard_cut);
        assert_eq!(reply.result.as_deref(), Some(HARD_CUT_TEXT));
        match done.event {
            Some(EventKind::ActionDone {
                hard_cut, result, ..
            }) => {
                assert!(hard_cut);
                assert_eq!(result, HARD_CUT_TEXT);
            }
            other => panic!("expected action_done, got {other:?}"),
        }
        // The node's own record keeps the plain outcome: a dashboard
        // reads "done" there, as for any other verb.
        assert_eq!(
            log.last(3).and_then(|r| r.result.clone()).as_deref(),
            Some("done")
        );

        // The same verb on a node that has a front panel is no hard cut.
        log.note("c-soft", CommandKind::Off, Target::Node(3), &one(8, 3), 600);
        let soft = FinishedJob {
            command: PlaneJobCommand::Node(NodeCommand::off(3)),
            ..finished(8, JobOutcome::Done)
        };
        let reply = log
            .finish(&soft, 700)
            .reply
            .expect("the command is finished");
        assert!(!reply.hard_cut);
        assert_eq!(reply.result.as_deref(), Some("done"));
    }

    /// A `force_off` whose node-off sequence failed and whose rail the
    /// controller cut anyway: both the ack and the event say the rail is
    /// down (ADR 0004, "`force_off` always ends with the rail down").
    ///
    /// The event matters as much as the ack: an accepted command's final
    /// ack is built out of it by `granite-fw`'s MQTT and HTTP paths, so
    /// a flag that is not on the event never reaches the operator.
    #[test]
    fn a_failed_job_that_cut_the_rail_says_so() {
        use crate::plane::NodeOptions;

        let mut log = JobLog::new();
        log.note(
            "c-force",
            CommandKind::ForceOff,
            Target::Node(3),
            &one(7, 3),
            100,
        );
        let cut = FinishedJob {
            command: PlaneJobCommand::Node(NodeCommand::force_off(3).with_opts(NodeOptions {
                escalate: granite_proto::Escalate::None,
                ..NodeOptions::DEFAULT
            })),
            rail_cut: true,
            ..finished(7, JobOutcome::Failed)
        };
        let done = log.finish(&cut, 500);
        let reply = done.reply.expect("the command is finished");
        assert!(!reply.ok, "the sequence really did fail");
        assert!(reply.rail_cut, "and the rail is down");
        match done.event {
            Some(EventKind::ActionFailed {
                rail_cut,
                hard_cut,
                ..
            }) => {
                assert!(rail_cut, "the event carries the cut");
                assert!(!hard_cut, "a node with a front panel is no hard cut");
            }
            other => panic!("expected action_failed, got {other:?}"),
        }
    }

    #[test]
    fn the_log_is_bounded() {
        let mut log = JobLog::new();
        for job in 0..(MAX_PENDING as JobId + 10) {
            log.note("c", CommandKind::On, Target::Node(1), &one(job + 1, 1), 0);
        }
        assert_eq!(log.len(), MAX_PENDING);
        assert!(log.pending(1).is_none(), "the oldest went first");
    }

    #[test]
    fn a_reapply_does_not_rewrite_the_callers_record() {
        let mut log = JobLog::new();
        log.note("c-1", CommandKind::Off, Target::Node(3), &one(7, 3), 100);
        log.finish(&finished(7, JobOutcome::Done), 500);
        // The controller's own OFF re-apply: no command behind it.
        let reapply = FinishedJob {
            id: 9,
            command: PlaneJobCommand::Node(NodeCommand::PowerOff { node: 3 }),
            ..finished(9, JobOutcome::Done)
        };
        log.finish(&reapply, 900);
        let record = log.last(3).expect("a last job");
        assert_eq!(record.job, 9);
        assert_ne!(record.id, "c-1", "the re-apply has its own record");
        assert_eq!(record.verb, "power_off");
        // The caller's command is still answered by id.
        let mine = log.record("c-1").expect("remembered");
        assert_eq!((mine.state, mine.job, mine.ok), ("done", 7, Some(true)));
    }

    #[test]
    fn another_commands_job_leaves_a_running_record_alone() {
        let mut log = JobLog::new();
        log.note("c-1", CommandKind::On, Target::Node(3), &one(7, 3), 100);
        log.note("c-2", CommandKind::Off, Target::Node(3), &one(8, 3), 200);
        log.finish(&finished(7, JobOutcome::Done), 500);
        let record = log.last(3).expect("a last job");
        assert_eq!((record.id.as_str(), record.job), ("c-2", 8));
        assert_eq!(record.result, None);
    }

    #[test]
    fn a_command_is_found_by_id_while_running_and_after() {
        let mut log = JobLog::new();
        log.note("c-1", CommandKind::On, Target::Node(3), &one(7, 3), 100);
        let running = log.record("c-1").expect("running");
        assert_eq!((running.state, running.job), ("pending", 7));
        assert_eq!(running.ok, None);
        log.finish(&finished(7, JobOutcome::Failed), 500);
        let done = log.record("c-1").expect("finished");
        assert_eq!(done.state, "done");
        assert_eq!(done.ok, Some(false));
        assert_eq!(done.finished_ms, Some(500));
        assert!(done.error.is_some());
        assert!(log.record("c-9").is_none());
    }

    #[test]
    fn finished_commands_are_kept_up_to_a_limit() {
        let mut log = JobLog::new();
        for i in 0..(MAX_DONE as u32 + 4) {
            let id = alloc::format!("c-{i}");
            log.note(&id, CommandKind::On, Target::Node(3), &one(i + 1, 3), 100);
            log.finish(&finished(i + 1, JobOutcome::Done), 200);
        }
        assert!(log.record("c-0").is_none(), "the oldest went first");
        assert!(log.record(&alloc::format!("c-{}", MAX_DONE + 3)).is_some());
        assert_eq!(log.records().len(), MAX_DONE);
    }
}
