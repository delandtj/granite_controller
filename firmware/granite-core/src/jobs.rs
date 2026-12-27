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
//! the worst outcome of the group. A node's `last_job` says how its own
//! job of the command went.

use alloc::collections::BTreeMap;
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

use crate::msg::{Code, CommandKind, End, EventKind, Latch, Origin, Outcome, Reply};
use crate::node::LastJob;
use crate::observed::Observed;
use crate::plane::{FinishedJob, JobId, JobOutcome};
use crate::{NodeId, Target};

/// Commands that can be running at once.
///
/// One per node is the worst an operator can produce by hand; the limit
/// is there so a client that submits and never reads cannot grow the
/// table without bound. A running command is never dropped, because its
/// ack would never come: with this many the next submit is refused as
/// `busy`.
pub const MAX_PENDING: usize = crate::MAX_NODES;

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
    /// Who asked for it. Left out for a client.
    #[serde(skip_serializing_if = "Origin::is_client")]
    pub origin: Origin,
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
    /// A command, rendered for the jobs route.
    fn of(command: &CommandRecord) -> Self {
        let mut record = JobRecord {
            id: command.command_id.clone(),
            state: "pending",
            verb: String::from(command.verb.as_str()),
            target: command.target,
            nodes: command.nodes.clone(),
            origin: command.origin,
            job: command.job(),
            started_ms: command.submitted_ms,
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
            rail_cut: command.rail_cut(),
        };
        if let CommandState::Done(end) = &command.state {
            let reply = end.reply(&command.command_id, command.job());
            record.state = "done";
            record.finished_ms = Some(end.finished_ms);
            record.ok = Some(reply.ok);
            record.result = reply.result;
            record.error = reply.error;
            record.outcome = Some(reply.outcome);
            record.code = reply.code;
            record.latch = reply.latch;
            record.total = reply.total;
            record.failed_count = reply.failed_count;
            record.hard_cut = reply.hard_cut;
        }
        record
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

/// How one plane job of a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct JobReport {
    outcome: JobOutcome,
    /// The same with its reason, as the node's `last_job` says it.
    end: End,
    finished_ms: u64,
    rail_cut: bool,
}

/// How a command ended: what its ack, its event and its record say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CommandEnd {
    /// When the last of its jobs reported \[ms\].
    pub finished_ms: u64,
    /// The typed end: the worst of a group, or the one job's own.
    pub end: End,
    /// How many jobs it had, and how many of them did not end `done`.
    pub total: u16,
    /// See `total`.
    pub failed: u16,
    /// As [`Reply::hard_cut`].
    pub hard_cut: bool,
    /// As [`Reply::rail_cut`].
    pub rail_cut: bool,
}

impl CommandEnd {
    fn reply(&self, id: &str, job: JobId) -> Reply {
        Reply::of_group(id, self.end, self.total, self.failed)
            .with_job(job)
            .with_hard_cut(self.hard_cut)
            .with_rail_cut(self.rail_cut)
    }

    fn event(&self, id: &str, node: Option<NodeId>, action: CommandKind) -> EventKind {
        let text = self.end.rendered(self.total, self.failed).to_string();
        let id = String::from(id);
        let End {
            outcome,
            code,
            latch,
        } = self.end;
        let (hard_cut, rail_cut) = (self.hard_cut, self.rail_cut);
        if outcome.is_ok() {
            EventKind::ActionDone {
                id,
                node,
                action,
                result: text,
                outcome,
                code,
                latch,
                hard_cut,
                rail_cut,
            }
        } else {
            EventKind::ActionFailed {
                id,
                node,
                action,
                error: text,
                outcome,
                code,
                latch,
                hard_cut,
                rail_cut,
            }
        }
    }
}

/// Where a command is. Entered once each, in this order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandState {
    /// Jobs of it are running.
    Pending,
    /// The last of its jobs has reported. Never left.
    Done(CommandEnd),
}

/// One command in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRecord {
    /// The command id the client chose, or a generated one.
    pub command_id: String,
    /// Who asked for it.
    pub origin: Origin,
    /// The verb.
    pub verb: CommandKind,
    /// What it acts on.
    pub target: Target,
    /// The nodes it acts on, as the dispatcher resolved them.
    pub nodes: Vec<NodeId>,
    /// When it was accepted \[ms\].
    pub submitted_ms: u64,
    /// Where it is.
    pub state: CommandState,
    /// The plane jobs it became, in submission order, with how each
    /// ended. One for a single node, one per present node for a verb on
    /// `all`.
    jobs: Vec<(SubmittedJob, Option<JobReport>)>,
    /// Its place in the order the commands were accepted in.
    seq: u32,
}

impl CommandRecord {
    /// The job id the acks carry: the first of the group.
    pub fn job(&self) -> JobId {
        self.jobs.first().map_or(0, |(j, _)| j.job)
    }

    /// True while jobs of it are running.
    pub const fn is_running(&self) -> bool {
        matches!(self.state, CommandState::Pending)
    }

    /// True when a job of the command had its rail cut by the controller
    /// ([`FinishedJob::rail_cut`]): a `force_off` on `all` says so once
    /// for the group, however many of its nodes needed the cut.
    fn rail_cut(&self) -> bool {
        self.jobs.iter().any(|(_, r)| r.is_some_and(|r| r.rail_cut))
    }

    /// The node's `last_job`, when this is the last command on it: how
    /// the job on that node went, which in a group is not how the group
    /// went.
    fn last_job(&self, node: NodeId) -> Option<LastJob> {
        let (job, report) = self.jobs.iter().find(|(j, _)| j.nodes.contains(&node))?;
        Some(LastJob {
            id: self.command_id.clone(),
            origin: self.origin,
            job: job.job,
            verb: String::from(self.verb.as_str()),
            started_ms: self.submitted_ms,
            finished_ms: report.map(|r| r.finished_ms),
            result: report.map(|r| r.end.text()),
            outcome: report.map(|r| r.end.outcome),
            code: report.and_then(|r| r.end.code),
            latch: report.and_then(|r| r.end.latch),
        })
    }

    /// The end of the command, once every job has reported.
    fn end(&self, now_ms: u64, hard_cut: bool) -> Option<CommandEnd> {
        let reports: Option<Vec<JobReport>> = self.jobs.iter().map(|(_, r)| *r).collect();
        command_end(&reports?, now_ms, hard_cut)
    }
}

/// What a command's jobs add up to: the worst outcome, how many of them
/// failed and how many there were.
///
/// A group is the worst outcome of its jobs with the counts beside it
/// and no code (ADR 0009 component 5). A single job is its own end, with
/// `hard_cut` taking the code where the verb cut the rail and the job
/// still ended well - a failed one keeps the reason it has.
fn command_end(reports: &[JobReport], now_ms: u64, hard_cut: bool) -> Option<CommandEnd> {
    let worst = reports.iter().max_by_key(|r| outcome_rank(r.outcome))?;
    let end = if reports.len() > 1 {
        End::of(Outcome::from(worst.outcome))
    } else if hard_cut && worst.outcome.is_ok() {
        End::coded(Outcome::Done, Code::HardCut)
    } else {
        worst.end
    };
    Some(CommandEnd {
        finished_ms: now_ms,
        end,
        total: count(reports.len()),
        failed: count(reports.iter().filter(|r| !r.outcome.is_ok()).count()),
        hard_cut,
        rail_cut: reports.iter().any(|r| r.rail_cut),
    })
}

/// How one job ended, typed (ADR 0009 components 1 to 3).
///
/// A rail-on verb whose slot ended latched names the latch: the plane's
/// own result was `ok` and would read "failed: ok" otherwise (ADR 0004,
/// "As built").
///
/// This end carries `already` and nothing else on a success: a hard cut
/// is the ack's and the job record's to report, where the text says so
/// too (see [`command_end`]).
fn job_end(finished: &FinishedJob) -> End {
    match (finished.latched, finished.code) {
        (Some(latch), _) => End::latched(Latch::from(latch)),
        _ if finished.no_host_light => End::coded(Outcome::Failed, Code::NoHostLight),
        (None, code) if !finished.outcome.is_ok() => End {
            outcome: finished.outcome.into(),
            code: code.map(Code::from),
            latch: None,
        },
        _ if finished.already_off => End::coded(Outcome::Done, Code::Already),
        _ => End::of(finished.outcome.into()),
    }
}

/// A job that ended, with everything the transports have to publish.
#[derive(Debug, Clone, PartialEq)]
pub struct JobDone {
    /// The command that has ended with it, by the job id its acks carry.
    /// `None` while other jobs of the command run, and for a job the log
    /// does not know.
    pub pending: Option<JobId>,
    /// The ack to publish on `.../ack/<id>` or to return from `?wait=1`.
    /// `None` while other jobs of the same command are still running.
    pub reply: Option<Reply>,
    /// The event to publish on `.../event`, on the same condition as
    /// the ack.
    pub event: Option<EventKind>,
    /// How this one job ended; for the last of a group, the group.
    pub outcome: JobOutcome,
    /// The rule whose command ended without doing what it was asked, for
    /// [`crate::rules::RuleEngine::acted`]: accepted is not done, and a
    /// `force_off` that met a busy slot ends `failed: conflict` later.
    /// Not for nodes that are gone, where asking again changes nothing.
    pub failed_rule: Option<u8>,
}

/// The command table (ADR 0008 components 3 and 4).
///
/// Every command is in it once, running or done. What a node's
/// `last_job`, the jobs route, an ack and an event say is worked out
/// from there and kept nowhere else.
#[derive(Debug, Clone, Default)]
pub struct JobLog {
    /// In the order they were accepted. At most [`MAX_PENDING`] running
    /// and [`MAX_DONE`] done.
    commands: VecDeque<CommandRecord>,
    /// The last job of a node whose last command has left the table, and
    /// that command's place in the order: `last_job` stays until there
    /// is another.
    left: BTreeMap<NodeId, (u32, LastJob)>,
    /// The next command's place in the order.
    next_seq: u32,
    /// Part of the ids the log makes up.
    boot: String,
    reapplies: u32,
}

impl JobLog {
    /// An empty log.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty log whose own command ids carry the controller's boot
    /// id, like the ones the API hands out: one from before a restart
    /// can then never be taken for one from after it.
    pub fn with_boot(boot: &str) -> Self {
        JobLog {
            boot: String::from(boot),
            ..Self::default()
        }
    }

    /// Record the jobs one command of a client was submitted as. False
    /// when there is no room ([`JobLog::is_full`]).
    pub fn note(
        &mut self,
        command_id: &str,
        verb: CommandKind,
        target: Target,
        jobs: &[SubmittedJob],
        now_ms: u64,
    ) -> bool {
        self.note_as(Origin::Client, command_id, verb, target, jobs, now_ms)
    }

    /// Record the jobs one command was submitted as, whoever asked.
    pub fn note_as(
        &mut self,
        origin: Origin,
        command_id: &str,
        verb: CommandKind,
        target: Target,
        jobs: &[SubmittedJob],
        now_ms: u64,
    ) -> bool {
        if !self.has_room(origin) {
            return false;
        }
        let mut nodes: Vec<NodeId> = jobs.iter().flat_map(|j| j.nodes.iter().copied()).collect();
        nodes.sort_unstable();
        nodes.dedup();
        let seq = self.take_seq();
        self.commands.push_back(CommandRecord {
            command_id: String::from(command_id),
            origin,
            verb,
            target,
            nodes,
            submitted_ms: now_ms,
            state: CommandState::Pending,
            jobs: jobs.iter().map(|j| (j.clone(), None)).collect(),
            seq,
        });
        true
    }

    /// Give the jobs the plane client started by itself a command: the
    /// `power_off` it puts back on a node that is meant to be off
    /// ([`crate::plane::PlaneClient::take_reapplied`]).
    pub fn adopt_reapplied(&mut self, jobs: &[(JobId, NodeId)], now_ms: u64) {
        for (job, node) in jobs {
            self.reapplies = self.reapplies.wrapping_add(1);
            let id = if self.boot.is_empty() {
                alloc::format!("reapply-{}", self.reapplies)
            } else {
                alloc::format!("reapply-{}-{}", self.boot, self.reapplies)
            };
            // With no room it stays a job without a command, which
            // `finish` can do with.
            self.note_as(
                Origin::Reapply,
                &id,
                CommandKind::PowerOff,
                Target::Node(*node),
                &[SubmittedJob::new(*job, alloc::vec![*node])],
                now_ms,
            );
        }
    }

    fn take_seq(&mut self) -> u32 {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        seq
    }

    fn running(&self) -> impl Iterator<Item = &CommandRecord> {
        self.commands.iter().filter(|c| c.is_running())
    }

    /// The running command that holds a job.
    pub fn pending(&self, job: JobId) -> Option<&CommandRecord> {
        self.running()
            .find(|c| c.jobs.iter().any(|(j, _)| j.job == job))
    }

    /// The first job a command id is waiting for, if it is waiting for
    /// one: the id its acks carry.
    pub fn job_of(&self, command_id: &str) -> Option<JobId> {
        self.running()
            .find(|c| c.command_id == command_id)
            .map(CommandRecord::job)
    }

    /// How many commands are running.
    pub fn len(&self) -> usize {
        self.running().count()
    }

    /// True when nothing is running.
    pub fn is_empty(&self) -> bool {
        self.running().next().is_none()
    }

    /// True when there is no room for another command until one ends.
    pub fn is_full(&self) -> bool {
        self.len() >= MAX_PENDING
    }

    /// Whether a command from `origin` can be taken. A rule always can: it
    /// may be the one that shuts a leaking block off, and there are only a
    /// few rules, each asking at most every few seconds.
    pub fn has_room(&self, origin: Origin) -> bool {
        origin == Origin::Rule || !self.is_full()
    }

    /// Fold a finished job into its command. The ack and the event come
    /// with the last job of it.
    pub fn finish(&mut self, finished: &FinishedJob, now_ms: u64) -> JobDone {
        let report = JobReport {
            outcome: finished.outcome,
            end: job_end(finished),
            finished_ms: now_ms,
            rail_cut: finished.rail_cut,
        };
        // A verb that took the host's power away without a shutdown says
        // so, in the flag, in the code and in words (ADR 0004, "Nodes
        // without a front panel"; ADR 0009 component 2).
        let hard_cut = finished.took_power();
        let open = |(job, report): &(SubmittedJob, Option<JobReport>)| {
            job.job == finished.id && report.is_none()
        };
        let Some(command) = self.commands.iter_mut().find(|c| c.jobs.iter().any(open)) else {
            return self.finish_unknown(finished, report, hard_cut);
        };
        for entry in command.jobs.iter_mut().filter(|entry| open(entry)) {
            entry.1 = Some(report);
        }
        let Some(end) = command.end(now_ms, hard_cut) else {
            return JobDone {
                pending: None,
                reply: None,
                event: None,
                outcome: finished.outcome,
                failed_rule: None,
            };
        };
        command.state = CommandState::Done(end);
        // The node only when the command became exactly one job.
        let node = match command.jobs.len() {
            1 => command.nodes.first().copied(),
            _ => None,
        };
        let outcome = command
            .jobs
            .iter()
            .filter_map(|(_, r)| r.map(|r| r.outcome))
            .max_by_key(|o| outcome_rank(*o))
            .unwrap_or(finished.outcome);
        let done = JobDone {
            pending: Some(command.job()),
            reply: Some(end.reply(&command.command_id, command.job())),
            event: Some(end.event(&command.command_id, node, command.verb)),
            outcome,
            failed_rule: (command.origin == Origin::Rule
                && !matches!(outcome, JobOutcome::Done | JobOutcome::Absent))
            .then(|| command.command_id.strip_prefix("rule-")?.parse().ok())
            .flatten(),
        };
        self.evict();
        done
    }

    /// A job no running command holds: it still writes its nodes'
    /// `last_job`, unless a command is running there, and still gets an
    /// ack and an event under its own number.
    fn finish_unknown(
        &mut self,
        finished: &FinishedJob,
        report: JobReport,
        hard_cut: bool,
    ) -> JobDone {
        let id = alloc::format!("job-{}", finished.id);
        let nodes = finished.command.nodes();
        let seq = self.take_seq();
        for node in &nodes {
            if self.running().any(|c| c.nodes.contains(node)) {
                continue;
            }
            let record = LastJob {
                id: id.clone(),
                origin: Origin::Client,
                job: finished.id,
                verb: String::from(finished.command.verb()),
                started_ms: finished.submitted_ms,
                finished_ms: Some(report.finished_ms),
                result: Some(report.end.text()),
                outcome: Some(report.end.outcome),
                code: report.end.code,
                latch: report.end.latch,
            };
            self.left.insert(*node, (seq, record));
        }
        let action = CommandKind::from_str_opt(finished.command.verb()).unwrap_or(CommandKind::On);
        let end = command_end(&[report], report.finished_ms, hard_cut);
        JobDone {
            pending: None,
            reply: end.map(|e| e.reply(&id, finished.id)),
            event: end.map(|e| e.event(&id, nodes.first().copied(), action)),
            outcome: finished.outcome,
            failed_rule: None,
        }
    }

    /// Drop the commands that ended longest ago, past [`MAX_DONE`].
    fn evict(&mut self) {
        while self.commands.len() - self.len() > MAX_DONE {
            let oldest = self
                .commands
                .iter()
                .enumerate()
                .filter_map(|(at, c)| match &c.state {
                    CommandState::Done(end) => Some((end.finished_ms, c.seq, at)),
                    CommandState::Pending => None,
                })
                .min();
            let Some(gone) = oldest.and_then(|(_, _, at)| self.commands.remove(at)) else {
                return;
            };
            for node in &gone.nodes {
                let newer = self.left.get(node).is_some_and(|(seq, _)| *seq > gone.seq);
                if !newer && let Some(record) = gone.last_job(*node) {
                    self.left.insert(*node, (gone.seq, record));
                }
            }
        }
    }

    /// The last job of one node: of the newest command that names it.
    pub fn last(&self, node: NodeId) -> Option<LastJob> {
        let newest = self.commands.iter().rev().find(|c| c.nodes.contains(&node));
        match (newest, self.left.get(&node)) {
            (Some(command), Some((seq, left))) if *seq > command.seq => Some(left.clone()),
            (Some(command), _) => command.last_job(node),
            (None, left) => left.map(|(_, record)| record.clone()),
        }
    }

    /// A command by id: still running, or among the last [`MAX_DONE`]
    /// that finished. The newest, when a client used an id twice.
    pub fn record(&self, command_id: &str) -> Option<JobRecord> {
        self.commands
            .iter()
            .rev()
            .find(|c| c.command_id == command_id)
            .map(JobRecord::of)
    }

    /// Every command the log can answer for: the running ones in the
    /// order they came in, then the finished ones, newest end first.
    pub fn records(&self) -> Vec<JobRecord> {
        let mut out: Vec<JobRecord> = self.commands.iter().map(JobRecord::of).collect();
        out.sort_by_key(|r| r.finished_ms.map_or((false, 0), |ms| (true, u64::MAX - ms)));
        out
    }

    /// Copy the per-node records into a snapshot, and the commands for
    /// `GET /api/v1/jobs/<id>`.
    pub fn apply(&self, observed: &mut Observed) {
        observed.jobs = self.records();
        for node in observed.nodes.iter_mut() {
            if let Some(record) = self.last(node.node) {
                node.last_job = Some(record);
            }
        }
    }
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
    fn a_running_command_is_never_dropped() {
        let mut log = JobLog::new();
        for job in 1..=MAX_PENDING as JobId {
            assert!(!log.is_full());
            assert!(log.note("c", CommandKind::On, Target::Node(1), &one(job, 1), 0));
        }
        assert!(log.is_full());
        assert!(!log.note("c", CommandKind::On, Target::Node(1), &one(99, 1), 0));
        assert_eq!(log.len(), MAX_PENDING);
        assert!(log.pending(1).is_some(), "the oldest still waits");
        assert!(!log.has_room(Origin::Client) && log.has_room(Origin::Rule));
        // The finished ones do not take its place either.
        log.finish(&finished_on(5, 1, JobOutcome::Done), 10);
        assert!(!log.is_full());
    }

    /// A node's `last_job` outlives the sixteen commands the jobs route
    /// remembers.
    #[test]
    fn a_last_job_stays_when_its_command_is_forgotten() {
        let mut log = JobLog::new();
        log.note("c-old", CommandKind::Off, Target::Node(5), &one(1000, 5), 50);
        log.finish(&finished_on(1000, 5, JobOutcome::Failed), 60);
        for i in 1..=MAX_DONE as u32 {
            log.note("c", CommandKind::On, Target::Node(3), &one(i, 3), 100);
            log.finish(&finished(i, JobOutcome::Done), 200);
        }
        assert!(log.record("c-old").is_none());
        let last = log.last(5).expect("still the last on node 5");
        assert_eq!((last.id.as_str(), last.verb.as_str()), ("c-old", "off"));
        assert_eq!(last.outcome, Some(Outcome::Failed));
        // Until there is a newer one.
        log.note("c-new", CommandKind::On, Target::Node(5), &one(2000, 5), 300);
        assert_eq!(log.last(5).expect("a last job").id, "c-new");
    }

    #[test]
    fn a_reapply_has_a_command_and_says_who_it_is() {
        let mut log = JobLog::with_boot("7f3a91c2");
        log.adopt_reapplied(&[(4, 3)], 100);
        let reapply = FinishedJob {
            command: PlaneJobCommand::Node(NodeCommand::PowerOff { node: 3 }),
            ..finished(4, JobOutcome::Done)
        };
        assert!(log.finish(&reapply, 200).event.is_some());
        let record = log.record("reapply-7f3a91c2-1").expect("in the table");
        assert_eq!((record.origin, record.state), (Origin::Reapply, "done"));
        let last = log.last(3).expect("a last job");
        assert_eq!((last.origin, last.job), (Origin::Reapply, 4));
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
