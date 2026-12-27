//! The acks a transport owes (`granite_core::acks`).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use granite_core::acks::{AckBook, Answer, OnAccepted};
use granite_core::msg::{Command, CommandKind, EventKind, Outcome, Reply};

const REPLY_MS: u64 = 20_000;
const JOB_MS: u64 = 60_000;
const OTA_MS: u64 = 600_000;

/// A reply channel the test fills by hand.
type Source = Rc<RefCell<VecDeque<Answer>>>;

fn read(source: &Source) -> Answer {
    source.borrow_mut().pop_front().unwrap_or(Answer::Empty)
}

fn open(book: &mut AckBook<Source>, id: &str, action: CommandKind, now: u64) -> Source {
    let source = Source::default();
    let rule = OnAccepted::of(action, JOB_MS, OTA_MS);
    book.open(
        &Command::new(id, action),
        rule,
        REPLY_MS,
        Rc::clone(&source),
        now,
    );
    source
}

fn accept(source: &Source, id: &str, job: Option<u32>) {
    let reply = Reply::accepted(id);
    let reply = match job {
        Some(job) => reply.with_job(job),
        None => reply,
    };
    source.borrow_mut().push_back(Answer::Reply(reply));
}

fn done(id: &str) -> EventKind {
    EventKind::ActionDone {
        id: id.into(),
        node: Some(1),
        action: CommandKind::Off,
        result: "done".into(),
        outcome: Outcome::Done,
        code: None,
        latch: None,
        hard_cut: false,
        rail_cut: true,
    }
}

fn failed(id: &str, action: CommandKind, outcome: Outcome) -> EventKind {
    EventKind::ActionFailed {
        id: id.into(),
        node: None,
        action,
        error: "busy".into(),
        outcome,
        code: None,
        latch: None,
        hard_cut: false,
        rail_cut: false,
    }
}

fn ota(phase: &str) -> EventKind {
    EventKind::Ota {
        phase: phase.into(),
        progress: None,
        detail: Some("read: reset".into()),
    }
}

#[test]
fn reply_then_completion() {
    let mut book = AckBook::new();
    let src = open(&mut book, "c1", CommandKind::Off, 0);
    accept(&src, "c1", Some(7));
    assert!(book.poll(10, read).is_empty());
    assert_eq!(book.event(&done("other"), 20), None);
    let ack = book.event(&done("c1"), 30).expect("the job ended");
    assert!(ack.ok && ack.rail_cut);
    assert_eq!(ack.job, Some(7));
    assert!(book.is_empty());
}

/// The bug of the audit's F4: the completion is read before the
/// `accepted` it belongs to.
#[test]
fn a_completion_before_the_reply_is_kept() {
    let mut book = AckBook::new();
    let src = open(&mut book, "c1", CommandKind::Off, 0);
    assert_eq!(book.event(&done("c1"), 5), None);
    accept(&src, "c1", Some(7));
    let acks = book.poll(10, read);
    assert_eq!(acks.len(), 1);
    assert!(acks[0].ok, "not `did not finish in time`");
    assert_eq!(acks[0].outcome, Outcome::Done);
    assert_eq!(acks[0].job, Some(7));
    assert!(book.is_empty());
}

#[test]
fn an_early_ota_failure_is_kept() {
    let mut book = AckBook::new();
    let src = open(&mut book, "o1", CommandKind::Ota, 0);
    assert_eq!(book.event(&ota("failed"), 5), None);
    accept(&src, "o1", None);
    let acks = book.poll(10, read);
    assert_eq!(acks[0].error.as_deref(), Some("read: reset"));
}

#[test]
fn a_refused_second_ota_leaves_the_first_running() {
    let mut book = AckBook::new();
    let first = open(&mut book, "o1", CommandKind::Ota, 0);
    accept(&first, "o1", None);
    let second = open(&mut book, "o2", CommandKind::Ota, 1);
    accept(&second, "o2", None);
    assert!(book.poll(10, read).is_empty());

    let refused = failed("o2", CommandKind::Ota, Outcome::Refused);
    let ack = book.event(&refused, 20_000).expect("the second is over");
    assert_eq!((ack.id.as_str(), ack.ok), ("o2", false));
    assert_eq!(book.len(), 1);

    assert_eq!(book.event(&ota("downloading"), 30_000), None);
    let ack = book.event(&ota("verified"), 40_000).expect("the first ended");
    assert_eq!((ack.id.as_str(), ack.ok), ("o1", true));
}

#[test]
fn an_ota_end_takes_one_command_only() {
    let mut book = AckBook::new();
    for id in ["o1", "o2"] {
        let src = open(&mut book, id, CommandKind::Ota, 0);
        accept(&src, id, None);
    }
    assert!(book.poll(1, read).is_empty());
    assert_eq!(book.event(&ota("failed"), 2).unwrap().id, "o1");
    assert_eq!(book.event(&ota("verified"), 3).unwrap().id, "o2");
}

#[test]
fn verbs_that_end_at_accepted() {
    let mut book = AckBook::new();
    for (id, action) in [
        ("r", CommandKind::Reboot),
        ("s", CommandKind::SwitchSave),
        ("p", CommandKind::ProbeScan),
    ] {
        let src = open(&mut book, id, action, 0);
        accept(&src, id, None);
    }
    let acks = book.poll(1, read);
    assert_eq!(acks[0].result.as_deref(), Some("rebooting"));
    assert_eq!(acks[1].outcome, Outcome::Accepted);
    assert_eq!(acks[2].outcome, Outcome::Accepted);
    assert!(book.is_empty());
}

#[test]
fn a_refusal_and_a_closed_channel_end_at_once() {
    let mut book = AckBook::new();
    let src = open(&mut book, "a", CommandKind::On, 0);
    src.borrow_mut()
        .push_back(Answer::Reply(Reply::err("a", "node 1 is not present")));
    let src = open(&mut book, "b", CommandKind::On, 0);
    src.borrow_mut().push_back(Answer::Gone);
    let acks = book.poll(1, read);
    assert_eq!(acks[0].error.as_deref(), Some("node 1 is not present"));
    assert_eq!(
        acks[1].error.as_deref(),
        Some("the controller task dropped the command")
    );
}

#[test]
fn both_deadlines() {
    let mut book = AckBook::new();
    open(&mut book, "a", CommandKind::On, 0);
    let src = open(&mut book, "b", CommandKind::On, 0);
    accept(&src, "b", Some(3));
    assert!(book.poll(1_000, read).is_empty());
    let acks = book.poll(REPLY_MS, read);
    assert_eq!(
        acks[0].error.as_deref(),
        Some("the controller task did not answer in time")
    );
    assert!(book.poll(1_000 + JOB_MS - 1, read).is_empty());
    let acks = book.poll(1_000 + JOB_MS, read);
    assert_eq!(
        acks[0].error.as_deref(),
        Some("the action did not finish in time")
    );
    assert_eq!(acks[0].job, Some(3));
}
