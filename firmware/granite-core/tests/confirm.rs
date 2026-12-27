//! Commit-confirm (ADR 0001 component 6, audit F1). The old logic was in
//! device code, so these are against the new machine only.

use granite_core::config::Section;
use granite_core::confirm::{
    ConfirmAction, ConfirmBook, ConfirmEvent, OVERDUE_MS, Stage, Why, step, window_s,
};

struct Rig {
    book: ConfirmBook,
    now_ms: u64,
}

impl Rig {
    fn new() -> Self {
        Rig {
            book: ConfirmBook::new(),
            now_ms: 1_000,
        }
    }

    fn feed(&mut self, event: ConfirmEvent) -> Vec<ConfirmAction> {
        let (book, actions) = step(core::mem::take(&mut self.book), event, self.now_ms);
        self.book = book;
        actions
    }

    fn stage(&mut self, section: Section, window_s: u32) -> u32 {
        assert!(
            self.feed(ConfirmEvent::Staged { section, window_s })
                .is_empty()
        );
        self.book.generation(section).expect("staged")
    }
}

#[test]
fn one_deadline_for_everything_staged() {
    let mut r = Rig::new();
    r.stage(Section::Net, 300);
    r.now_ms = 200_000;
    r.stage(Section::Mqtt, 300);
    assert_eq!(r.book.staged(), vec![Section::Net, Section::Mqtt]);
    assert_eq!(r.book.seconds_left(r.now_ms), 300);
    // Where the network thread used to restart on its own.
    r.now_ms = 301_000;
    assert!(r.feed(ConfirmEvent::Tick).is_empty());
    assert!(!r.book.net_overdue(r.now_ms));
    r.now_ms = 500_000;
    let actions = r.feed(ConfirmEvent::Tick);
    assert!(actions.contains(&ConfirmAction::Reboot));
    assert!(actions.contains(&ConfirmAction::Undo {
        section: Section::Net,
        why: Why::Timeout
    }));
    assert!(r.book.staged().is_empty());
}

#[test]
fn a_net_change_nobody_reverted_is_overdue() {
    let mut r = Rig::new();
    assert!(!r.book.net_overdue(u64::MAX));
    r.stage(Section::Net, 60);
    assert!(!r.book.net_overdue(61_000));
    assert!(r.book.net_overdue(61_000 + OVERDUE_MS), "nobody ticked");
    // The restart that was asked for did not happen either.
    r.now_ms = 61_000;
    r.feed(ConfirmEvent::Tick);
    assert!(r.book.net_overdue(61_000 + OVERDUE_MS));
    assert_eq!(r.feed(ConfirmEvent::Tick), vec![ConfirmAction::Reboot]);
}

#[test]
fn a_failed_flash_write_is_no_confirm() {
    let mut r = Rig::new();
    let generation = r.stage(Section::Net, 60);
    let section = Section::Net;
    assert_eq!(
        r.feed(ConfirmEvent::Confirm),
        vec![ConfirmAction::Promote {
            section,
            generation
        }]
    );
    r.feed(ConfirmEvent::Stored {
        section,
        generation,
        ok: false,
    });
    assert_eq!(r.book.staged(), vec![Section::Net]);
    assert_eq!(r.book.seconds_left(1_000), 60, "the same window");
    r.now_ms = 61_000;
    assert!(r.feed(ConfirmEvent::Tick).contains(&ConfirmAction::Reboot));
}

#[test]
fn a_stored_section_is_done() {
    let mut r = Rig::new();
    let generation = r.stage(Section::Net, 60);
    r.feed(ConfirmEvent::Confirm);
    r.feed(ConfirmEvent::Stored {
        section: Section::Net,
        generation,
        ok: true,
    });
    assert_eq!(r.book.stage(Section::Net), None);
    r.now_ms = 1_000_000;
    assert!(r.feed(ConfirmEvent::Tick).is_empty());
    assert!(!r.book.net_overdue(r.now_ms));
    assert!(r.feed(ConfirmEvent::Confirm).is_empty(), "nothing staged");
}

#[test]
fn only_the_session_of_the_staged_broker_confirms_it() {
    let mut r = Rig::new();
    let section = Section::Mqtt;
    let first = r.stage(section, 300);
    r.stage(Section::Sec, 300);
    let second = r.stage(section, 300);
    assert_ne!(first, second);
    assert!(
        r.feed(ConfirmEvent::ConfirmOne {
            section,
            generation: first
        })
        .is_empty()
    );
    assert_eq!(
        r.feed(ConfirmEvent::ConfirmOne {
            section,
            generation: second
        }),
        vec![ConfirmAction::Promote {
            section,
            generation: second
        }],
        "and nothing but the broker section"
    );
}

#[test]
fn staging_again_cancels_the_queued_restore() {
    let mut r = Rig::new();
    let section = Section::Mqtt;
    let why = Why::Asked;
    r.stage(section, 300);
    assert_eq!(
        r.feed(ConfirmEvent::Revert),
        vec![ConfirmAction::Undo { section, why }]
    );
    let restore = vec![ConfirmAction::Restore { section, why }];
    assert_eq!(r.feed(ConfirmEvent::Tick), restore);
    assert_eq!(r.feed(ConfirmEvent::Tick), restore, "until it is done");

    let generation = r.stage(section, 300);
    assert!(r.feed(ConfirmEvent::Tick).is_empty());
    // A restore that was under way reports in: not about this value.
    r.feed(ConfirmEvent::Restored { section });
    assert_eq!(r.book.generation(section), Some(generation));
}

#[test]
fn a_restore_ends_when_the_live_value_is_back() {
    let mut r = Rig::new();
    r.stage(Section::Sec, 5);
    r.now_ms = 6_000;
    assert_eq!(r.feed(ConfirmEvent::Tick).len(), 2);
    r.feed(ConfirmEvent::Restored {
        section: Section::Sec,
    });
    assert_eq!(r.book.stage(Section::Sec), None);
}

#[test]
fn a_write_of_the_previous_value_does_not_confirm_the_next() {
    let mut r = Rig::new();
    let section = Section::Mqtt;
    let old = r.stage(section, 300);
    r.feed(ConfirmEvent::Confirm);
    let new = r.stage(section, 300);
    r.feed(ConfirmEvent::Stored {
        section,
        generation: old,
        ok: true,
    });
    assert_eq!(
        r.book.stage(section),
        Some(Stage::Staged { generation: new })
    );
}

#[test]
fn net_brings_its_own_window() {
    assert_eq!(window_s(Section::Net, r#"{"t_confirm_s":60}"#), 60);
    assert_eq!(window_s(Section::Net, r#"{"t_confirm_s":0}"#), 300);
    assert_eq!(window_s(Section::Mqtt, r#"{"t_confirm_s":60}"#), 300);
}
