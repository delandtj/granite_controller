//! The typed end of a command, and the one renderer behind its text
//! (ADR 0009).
//!
//! This file is the ADR's `code` table as a test: every row's typed
//! value renders to the sentence the firmware has always sent, so a
//! client that moved to `outcome` / `code` / `latch` and one that still
//! reads `result` / `error` cannot be told different things.
//!
//! It also pins the three invariants the ADR's Verification asks for:
//!
//! - `ok == matches!(outcome, Accepted | Done)` for every reply;
//! - a `latched` code always has a `latch`, and nothing else has one;
//! - the `latch` uses the fault spelling (`power_limit`) while the text
//!   keeps the status bit's name (`power_limit_tripped`).

use granite_core::dispatch::Refusal;
use granite_core::jobs::{JobLog, SubmittedJob, result_code_name};
use granite_core::msg::{Code, CommandKind, End, Latch, Outcome, Reply};
use granite_core::plane::{
    Command as PlaneJob, FinishedJob, HARD_CUT_TEXT, JobOutcome, NodeCommand, NodeOptions,
    SlotLatch,
};
use granite_core::{NodeId, Target};

use granite_proto::ResultCode;

/// Every reply this file builds, so the invariants below are checked
/// over all of them at once.
fn check_invariants(reply: &Reply) {
    assert_eq!(
        reply.ok,
        matches!(reply.outcome, Outcome::Accepted | Outcome::Done),
        "ok disagrees with the outcome: {reply:?}"
    );
    assert_eq!(
        reply.latch.is_some(),
        reply.code == Some(Code::Latched),
        "a latch belongs to the `latched` code and to nothing else: {reply:?}"
    );
    if reply.ok {
        assert!(reply.error.is_none(), "{reply:?}");
    } else {
        assert!(reply.result.is_none(), "{reply:?}");
    }
}

/// The ADR 0009 `code` table: the typed value and the text it renders
/// to, for everything the renderer answers for.
#[test]
fn every_row_of_the_code_table_renders_to_its_text() {
    let rows: Vec<(End, &str)> = vec![
        // done
        (End::of(Outcome::Done), "done"),
        (End::coded(Outcome::Done, Code::Already), "done"),
        (End::coded(Outcome::Done, Code::HardCut), HARD_CUT_TEXT),
        (End::coded(Outcome::Done, Code::IntentCleared), "cleared"),
        // failed: the plane's own result code, unchanged
        (
            End::coded(Outcome::Failed, Code::NoHostLight),
            "failed: no_host_light",
        ),
        (
            End::coded(Outcome::Failed, Code::Conflict),
            "failed: conflict",
        ),
        (End::coded(Outcome::Failed, Code::Busy), "failed: busy"),
        (
            End::coded(Outcome::Failed, Code::BadArgument),
            "failed: bad_argument",
        ),
        (
            End::coded(Outcome::Failed, Code::NotPresent),
            "failed: not_present",
        ),
        (
            End::coded(Outcome::Failed, Code::Refused),
            "failed: refused",
        ),
        (End::coded(Outcome::Failed, Code::Failed), "failed: failed"),
        (End::of(Outcome::Failed), "failed"),
        // failed: a rail-on verb whose slot stayed latched
        (End::latched(Latch::Tripped), "slot latched: tripped"),
        (
            End::latched(Latch::PowerLimit),
            "slot latched: power_limit_tripped",
        ),
        (
            End::latched(Latch::UnitLatchedOff),
            "slot latched: unit_latched_off",
        ),
        // absent
        (
            End::coded(Outcome::Absent, Code::NotPresent),
            "absent: not_present",
        ),
        (
            End::coded(Outcome::Absent, Code::PlaneNotPresent),
            "absent: plane_not_present",
        ),
        (
            End::coded(Outcome::Absent, Code::UnitNotPresent),
            "absent: unit_not_present",
        ),
        (End::of(Outcome::Absent), "absent"),
        // the two outcomes with no code at all
        (End::of(Outcome::LinkLost), "link_lost"),
        (End::of(Outcome::TimedOut), "timed_out"),
        // and the one outcome that is not an end
        (End::of(Outcome::Accepted), "accepted"),
    ];
    for (end, text) in rows {
        assert_eq!(end.text(), text, "{end:?}");
        let reply = Reply::of_end("c-1", end);
        check_invariants(&reply);
        assert_eq!(
            reply.result.as_deref().or(reply.error.as_deref()),
            Some(text),
            "{end:?}"
        );
        assert_eq!(reply.outcome, end.outcome);
        assert_eq!(reply.code, end.code);
        assert_eq!(reply.latch, end.latch);
    }
}

/// The refusal rows of the same table: the sentence names the node, the
/// plane or the verb, so it travels with the code instead of being
/// rendered (ADR 0009 component 7).
#[test]
fn every_refusal_row_keeps_its_sentence_and_gains_a_code() {
    let rows: Vec<(Refusal, Code, &str)> = vec![
        (
            Refusal::not_present(40),
            Code::NotPresent,
            "node 40 is not present",
        ),
        (
            Refusal::node_plane_not_present(40, 4),
            Code::PlaneNotPresent,
            "node 40 is on plane 4 which is not present",
        ),
        (
            Refusal::plane_not_present(3),
            Code::PlaneNotPresent,
            "plane 3 is not present",
        ),
        (
            Refusal::unit_not_present(1, 2),
            Code::UnitNotPresent,
            "unit 2 of plane 1 is not present",
        ),
        (
            Refusal::none_present(),
            Code::NonePresent,
            "no node is present",
        ),
        (
            Refusal::bad_target("65 is not a node id"),
            Code::BadTarget,
            "65 is not a node id",
        ),
        (
            Refusal::bad_target("plane9 is not a target"),
            Code::BadTarget,
            "plane9 is not a target",
        ),
        (
            Refusal::bad_target("press needs a single node target"),
            Code::BadTarget,
            "press needs a single node target",
        ),
        (
            Refusal::bad_target("this action needs a plane target"),
            Code::BadTarget,
            "this action needs a plane target",
        ),
        (
            Refusal::bad_target("this action needs a unit target"),
            Code::BadTarget,
            "this action needs a unit target",
        ),
        (
            Refusal::bad_target("probe_scan is not a node action"),
            Code::BadTarget,
            "probe_scan is not a node action",
        ),
        (
            Refusal::no_front_panel(5, "reset"),
            Code::NoFrontPanel,
            "node 5 has no front panel, so reset reaches nothing",
        ),
        // `bad_argument` has no producer among the node verbs today -
        // `press` takes its defaults rather than refusing - so this row
        // only pins that the sentence travels unchanged when one
        // appears.
        (
            Refusal::bad_argument("args.ms is out of range"),
            Code::BadArgument,
            "args.ms is out of range",
        ),
    ];
    for (refusal, code, text) in rows {
        assert_eq!(refusal.code, code, "{refusal:?}");
        assert_eq!(refusal.text, text);
        let reply = Reply::refused("c-2", &refusal);
        check_invariants(&reply);
        assert_eq!(reply.outcome, Outcome::Refused);
        assert_eq!(reply.code, Some(code));
        assert_eq!(reply.error.as_deref(), Some(text));
    }
}

/// A command that is not a node verb: an outcome and no code, with its
/// own words (ADR 0009 component 2).
#[test]
fn a_command_that_is_not_a_node_verb_has_an_outcome_and_no_code() {
    let saved = Reply::ok("c-3", "saved");
    check_invariants(&saved);
    assert_eq!(saved.outcome, Outcome::Done);
    assert_eq!(saved.code, None);
    assert_eq!(saved.result.as_deref(), Some("saved"));

    let nothing = Reply::err("c-4", "nothing is staged");
    check_invariants(&nothing);
    assert_eq!(nothing.outcome, Outcome::Refused);
    assert_eq!(nothing.code, None);
    assert_eq!(nothing.error.as_deref(), Some("nothing is staged"));

    let queued = Reply::accepted("c-5");
    check_invariants(&queued);
    assert_eq!(queued.outcome, Outcome::Accepted);
    assert_eq!(queued.result.as_deref(), Some("accepted"));
}

/// The plane's result code keeps the one spelling it had: the text of a
/// failed job and the typed `code` are the same word.
#[test]
fn a_plane_result_code_has_one_spelling() {
    for code in [
        ResultCode::Ok,
        ResultCode::Accepted,
        ResultCode::Busy,
        ResultCode::BadArgument,
        ResultCode::Conflict,
        ResultCode::NotPresent,
        ResultCode::UnknownTag,
        ResultCode::Refused,
        ResultCode::Failed,
    ] {
        let typed = Code::from(code);
        assert_eq!(
            typed.as_str(),
            result_code_name(code),
            "the typed code and the text name of {code:?} differ"
        );
        assert_eq!(
            End::coded(Outcome::Failed, typed).text(),
            format!("failed: {}", result_code_name(code))
        );
    }
}

/// The latch has two names on purpose and they stay apart: the fault
/// name in the typed field, the status bit's name in the sentence
/// (ADR 0009 component 3).
#[test]
fn a_latch_is_a_fault_name_in_the_field_and_a_bit_name_in_the_text() {
    for (slot, latch, fault, text) in [
        (SlotLatch::Tripped, Latch::Tripped, "tripped", "tripped"),
        (
            SlotLatch::PowerLimitTripped,
            Latch::PowerLimit,
            "power_limit",
            "power_limit_tripped",
        ),
        (
            SlotLatch::UnitLatchedOff,
            Latch::UnitLatchedOff,
            "unit_latched_off",
            "unit_latched_off",
        ),
    ] {
        assert_eq!(Latch::from(slot), latch);
        assert_eq!(latch.as_str(), fault, "the typed field is the fault name");
        assert_eq!(slot.as_str(), text, "the sentence keeps the bit's name");
        assert_eq!(End::latched(latch).text(), format!("slot latched: {text}"));
    }
}

/// A finished job: the typed end and the text come out of one place, in
/// the ack, the event and the node's own record.
#[test]
fn a_finished_job_carries_the_typed_end_everywhere() {
    for (outcome, code, latched, already, want_end, want_text) in [
        (
            JobOutcome::Done,
            None,
            None,
            false,
            End::of(Outcome::Done),
            "done",
        ),
        (
            JobOutcome::Done,
            None,
            None,
            true,
            End::coded(Outcome::Done, Code::Already),
            "done",
        ),
        (
            JobOutcome::Failed,
            Some(ResultCode::Conflict),
            None,
            false,
            End::coded(Outcome::Failed, Code::Conflict),
            "failed: conflict",
        ),
        (
            JobOutcome::Failed,
            Some(ResultCode::Ok),
            Some(SlotLatch::PowerLimitTripped),
            false,
            End::latched(Latch::PowerLimit),
            "slot latched: power_limit_tripped",
        ),
        (
            JobOutcome::Absent,
            Some(ResultCode::NotPresent),
            None,
            false,
            End::coded(Outcome::Absent, Code::NotPresent),
            "absent: not_present",
        ),
        (
            JobOutcome::LinkLost,
            None,
            None,
            false,
            End::of(Outcome::LinkLost),
            "link_lost",
        ),
        (
            JobOutcome::TimedOut,
            None,
            None,
            false,
            End::of(Outcome::TimedOut),
            "timed_out",
        ),
    ] {
        let node: NodeId = 3;
        let mut log = JobLog::new();
        log.note(
            "c-job",
            CommandKind::Off,
            Target::Node(node),
            &[SubmittedJob::new(7, vec![node])],
            100,
        );
        let finished = FinishedJob {
            id: 7,
            command: PlaneJob::Node(NodeCommand::off(node)),
            outcome,
            code,
            submitted_ms: 100,
            finished_ms: 500,
            rail_cut: false,
            latched,
            no_host_light: false,
            already_off: already,
        };
        let done = log.finish(&finished, 500);
        let reply = done.reply.expect("the command is finished");
        check_invariants(&reply);
        assert_eq!(
            (reply.outcome, reply.code, reply.latch),
            (want_end.outcome, want_end.code, want_end.latch),
            "{outcome:?} {code:?} {latched:?}"
        );
        assert_eq!(
            reply.result.as_deref().or(reply.error.as_deref()),
            Some(want_text)
        );
        assert_eq!(
            reply.total, None,
            "a command on one node publishes no group counts"
        );
        // The event says the same, and so does the job record.
        let end = done
            .event
            .as_ref()
            .and_then(granite_core::msg::EventKind::end)
            .expect("an end on the event");
        assert_eq!(end, want_end);
        let record = log.record("c-job").expect("remembered");
        assert_eq!(record.outcome, Some(want_end.outcome));
        assert_eq!(record.code, want_end.code);
        assert_eq!(record.latch, want_end.latch);
        // And the node's own last job, whose text is the plain outcome.
        let last = log.last(node).expect("a last job");
        assert_eq!(last.outcome, Some(want_end.outcome));
        assert_eq!(last.result.as_deref(), Some(want_text));
    }
}

/// A hard cut is a `done` with a code, in the ack and the event; the
/// node's own record keeps the plain outcome it always had (ADR 0004,
/// "Nodes without a front panel").
#[test]
fn a_hard_cut_is_a_coded_done() {
    let mut log = JobLog::new();
    log.note(
        "c-cut",
        CommandKind::Off,
        Target::Node(3),
        &[SubmittedJob::new(7, vec![3])],
        100,
    );
    let finished = FinishedJob {
        id: 7,
        command: PlaneJob::Node(
            NodeCommand::off(3).with_opts(NodeOptions::DEFAULT.without_front_panel()),
        ),
        outcome: JobOutcome::Done,
        code: None,
        submitted_ms: 100,
        finished_ms: 500,
        rail_cut: false,
        latched: None,
        no_host_light: false,
        already_off: false,
    };
    let reply = log
        .finish(&finished, 500)
        .reply
        .expect("the command is finished");
    check_invariants(&reply);
    assert_eq!(reply.outcome, Outcome::Done);
    assert_eq!(reply.code, Some(Code::HardCut));
    assert!(reply.hard_cut, "the flag is kept beside the code");
    assert_eq!(reply.result.as_deref(), Some(HARD_CUT_TEXT));
    let last = log.last(3).expect("a last job");
    assert_eq!(last.result.as_deref(), Some("done"));
    assert_eq!(last.code, None, "the record's text is the plain outcome");
}

/// A command over more than one node: the counts and the worst outcome,
/// and no code or latch at all (ADR 0009 component 5).
#[test]
fn a_group_reports_counts_and_no_code() {
    let mut log = JobLog::new();
    let jobs = vec![
        SubmittedJob::new(1, vec![1]),
        SubmittedJob::new(2, vec![2]),
        SubmittedJob::new(3, vec![3]),
    ];
    log.note("c-all", CommandKind::ForceOff, Target::All, &jobs, 100);
    let mut reply = None;
    for (job, node, outcome, code) in [
        (1u32, 1 as NodeId, JobOutcome::Done, None),
        (2, 2, JobOutcome::Failed, Some(ResultCode::Conflict)),
        (3, 3, JobOutcome::Failed, Some(ResultCode::Busy)),
    ] {
        let finished = FinishedJob {
            id: job,
            command: PlaneJob::Node(NodeCommand::force_off(node)),
            outcome,
            code,
            submitted_ms: 100,
            finished_ms: 500,
            rail_cut: false,
            latched: None,
            no_host_light: false,
            already_off: false,
        };
        reply = log.finish(&finished, 500).reply.or(reply);
    }
    let reply = reply.expect("the group is finished");
    check_invariants(&reply);
    assert_eq!(reply.outcome, Outcome::Failed, "the worst of the three");
    assert_eq!(reply.code, None, "a group names no single reason");
    assert_eq!(reply.latch, None);
    assert_eq!((reply.total, reply.failed_count), (Some(3), Some(2)));
    assert_eq!(reply.error.as_deref(), Some("2 of 3 failed: failed"));
    // The job record carries the same counts.
    let record = log.record("c-all").expect("remembered");
    assert_eq!((record.total, record.failed_count), (Some(3), Some(2)));
    assert_eq!(record.code, None);
    // Each node still has its own job's end.
    assert_eq!(log.last(2).and_then(|r| r.code), Some(Code::Conflict));
    assert_eq!(log.last(3).and_then(|r| r.code), Some(Code::Busy));
}

/// A group every job of which did what it was asked keeps its one-word
/// text, as before the counts existed.
#[test]
fn a_group_that_worked_says_the_outcome() {
    let mut log = JobLog::new();
    let jobs = vec![SubmittedJob::new(1, vec![1]), SubmittedJob::new(2, vec![2])];
    log.note("c-ok", CommandKind::On, Target::All, &jobs, 100);
    let mut reply = None;
    for (job, node) in [(1u32, 1 as NodeId), (2, 2)] {
        let finished = FinishedJob {
            id: job,
            command: PlaneJob::Node(NodeCommand::on(node)),
            outcome: JobOutcome::Done,
            code: None,
            submitted_ms: 100,
            finished_ms: 500,
            rail_cut: false,
            latched: None,
            no_host_light: false,
            already_off: false,
        };
        reply = log.finish(&finished, 500).reply.or(reply);
    }
    let reply = reply.expect("the group is finished");
    check_invariants(&reply);
    assert_eq!(reply.result.as_deref(), Some("done"));
    assert_eq!((reply.total, reply.failed_count), (Some(2), Some(0)));
}
