//! The block switch's confirm window (`granite_core::switch::window`).

use granite_core::switch::window::{
    SAVE_RETRY_MS, UNDO_RETRY_MS, Window, WindowAction, WindowEvent, step,
};
use granite_core::switch::{
    DesiredPort, DesiredStorm, Duplex, Jumbo, Layout, LoopCfg, LoopMode, PortCfg, Speed, StormPort,
    SwitchDesired, SwitchInfo, SwitchState, undo_desired,
};

/// Drives one window the way the worker does.
struct Bench {
    window: Window,
    now: u64,
}

impl Bench {
    fn new() -> Self {
        Bench {
            window: Window::Clean,
            now: 1_000,
        }
    }

    fn feed(&mut self, event: WindowEvent<'_>) -> Option<WindowAction> {
        let (next, action) = step(core::mem::take(&mut self.window), event, self.now);
        self.window = next;
        action
    }

    /// Stage and write one change; gives back nothing, checks the action.
    fn stage(&mut self, state: &SwitchState, desired: &SwitchDesired) {
        assert_eq!(self.feed(WindowEvent::Staged), Some(WindowAction::Apply));
        assert_eq!(self.feed(WindowEvent::Write { state, desired }), None);
    }
}

fn switch(jumbo: bool, mode: LoopMode, port_1: bool) -> SwitchState {
    SwitchState {
        info: Some(SwitchInfo {
            mac: "AA:BB:CC:00:00:01".into(),
            ..SwitchInfo::default()
        }),
        jumbo: Some(Jumbo {
            enabled: jumbo,
            size: 9_216,
        }),
        loop_cfg: Some(LoopCfg {
            mode,
            ..LoopCfg::default()
        }),
        ports: vec![PortCfg {
            port: 1,
            enabled: port_1,
            duplex: Duplex::Auto,
            duplex_actual: Duplex::Auto,
            speed: Speed::Auto,
            speed_actual: Speed::Auto,
            flow: false,
            flow_actual: false,
        }],
        ..SwitchState::default()
    }
}

fn jumbo() -> SwitchDesired {
    SwitchDesired {
        jumbo: Some(9_216),
        ..SwitchDesired::default()
    }
}

fn loop_and_port() -> SwitchDesired {
    SwitchDesired {
        loop_mode: Some(LoopMode::Loop),
        ports: vec![DesiredPort {
            port: 1,
            enabled: Some(false),
            ..DesiredPort::default()
        }],
        ..SwitchDesired::default()
    }
}

/// The audit's F2: the second stage replaced the snapshot, so a revert
/// went back to the first unconfirmed change.
#[test]
fn a_revert_after_two_changes_goes_to_the_confirmed_state() {
    let confirmed = switch(false, LoopMode::Off, true);
    let after_first = switch(true, LoopMode::Off, true);
    let mut b = Bench::new();
    b.stage(&confirmed, &jumbo());
    b.stage(&after_first, &loop_and_port());

    assert_eq!(b.feed(WindowEvent::Revert), Some(WindowAction::Undo));
    let undo = b.window.undo().expect("something to undo");
    let back = undo_desired(Layout::widest(), &undo.baseline, &undo.touched);
    assert_eq!(back.jumbo, Some(0), "the first change goes too");
    assert_eq!(back.loop_mode, Some(LoopMode::Off));
    assert_eq!(back.ports[0].enabled, Some(true));
    assert_eq!(b.feed(WindowEvent::Undone(true)), None);
    assert_eq!(b.window, Window::Clean);
}

/// The storm page is read only once a change mentions it.
#[test]
fn a_page_first_read_for_the_second_change_is_in_the_baseline() {
    let storm = |ports: &str| SwitchDesired {
        storm: Some(DesiredStorm {
            ports: ports.into(),
            bcast_kbps: Some(1_000),
            ..DesiredStorm::default()
        }),
        ..SwitchDesired::default()
    };
    let with_storm = |bcast| SwitchState {
        storm: (1..=4)
            .map(|port| StormPort {
                port,
                bcast,
                ..StormPort::default()
            })
            .collect(),
        ..switch(true, LoopMode::Off, true)
    };
    let mut b = Bench::new();
    b.stage(&switch(false, LoopMode::Off, true), &jumbo());
    b.stage(&with_storm(None), &storm("1-2"));
    b.stage(&with_storm(Some(1_000)), &storm("4"));
    let undo = b.window.undo().expect("something to undo");
    let back = undo_desired(Layout::widest(), &undo.baseline, &undo.touched);
    let storm = back.storm.expect("the storm limits go back");
    assert_eq!(storm.ports, "1,2,4");
    assert_eq!(storm.bcast_kbps, Some(0), "unlimited, as it was");
}

#[test]
fn nothing_unconfirmed_is_saved() {
    let mut b = Bench::new();
    assert!(b.window.may_save() && b.window.may_enforce());
    assert_eq!(b.feed(WindowEvent::Staged), Some(WindowAction::Apply));
    assert!(!b.window.may_enforce(), "staged, even before it is written");
    let state = switch(false, LoopMode::Off, true);
    let desired = jumbo();
    b.feed(WindowEvent::Write {
        state: &state,
        desired: &desired,
    });
    assert!(!b.window.may_save() && !b.window.may_enforce());
    // A save that went out all the same is no confirm.
    b.feed(WindowEvent::Saved(true));
    assert!(b.window.undo().is_some());
    b.feed(WindowEvent::Revert);
    assert!(!b.window.may_save() && !b.window.may_enforce() && !b.window.may_apply());
}

#[test]
fn a_failed_save_is_tried_again() {
    let mut b = Bench::new();
    b.stage(&switch(false, LoopMode::Off, true), &jumbo());
    assert_eq!(b.feed(WindowEvent::Confirmed), Some(WindowAction::Save));
    b.feed(WindowEvent::Saved(false));
    assert!(matches!(b.window, Window::SaveOwed { .. }));
    assert_eq!(b.feed(WindowEvent::Tick), None);
    b.now += SAVE_RETRY_MS;
    assert_eq!(b.feed(WindowEvent::Tick), Some(WindowAction::Save));
    b.feed(WindowEvent::Saved(true));
    assert_eq!(b.window, Window::Clean);
}

/// Were the new change written first, no save could store the confirmed
/// one without it.
#[test]
fn a_change_staged_while_a_save_is_owed_waits_for_it() {
    let mut b = Bench::new();
    b.stage(&switch(false, LoopMode::Off, true), &jumbo());
    b.feed(WindowEvent::Confirmed);
    b.feed(WindowEvent::Saved(false));
    assert_eq!(b.feed(WindowEvent::Staged), Some(WindowAction::Save));
    assert!(!b.window.may_apply());
    b.feed(WindowEvent::Saved(false));
    b.now += SAVE_RETRY_MS;
    assert_eq!(b.feed(WindowEvent::Tick), Some(WindowAction::Save));
    assert_eq!(b.feed(WindowEvent::Saved(true)), Some(WindowAction::Apply));
    assert_eq!(b.window, Window::Unconfirmed { undo: None });

    // Given up while it waits: the save is still owed.
    let owed = Window::Waiting { retry_at_ms: 5 };
    assert_eq!(
        step(owed, WindowEvent::Revert, 1),
        (Window::SaveOwed { retry_at_ms: 5 }, None)
    );
}

#[test]
fn a_revert_that_failed_is_tried_again() {
    let confirmed = switch(false, LoopMode::Off, true);
    let mut b = Bench::new();
    b.stage(&confirmed, &jumbo());
    b.feed(WindowEvent::Revert);
    b.feed(WindowEvent::Undone(false));
    assert_eq!(b.feed(WindowEvent::Tick), None);
    b.now += UNDO_RETRY_MS;
    assert_eq!(b.feed(WindowEvent::Tick), Some(WindowAction::Undo));
    // Staged over it: the baseline is still the confirmed state.
    b.stage(&switch(true, LoopMode::Off, true), &loop_and_port());
    let undo = b.window.undo().expect("something to undo");
    assert_eq!(undo.baseline.jumbo, confirmed.jumbo);
}

#[test]
fn a_reboot_drops_what_was_not_saved() {
    let state = switch(false, LoopMode::Off, true);
    let mut b = Bench::new();
    b.stage(&state, &jumbo());
    b.feed(WindowEvent::Rebooted);
    assert_eq!(b.window, Window::Unconfirmed { undo: None });
    assert_eq!(b.feed(WindowEvent::Confirmed), None, "nothing to save");
    assert_eq!(b.window, Window::Clean);

    b.stage(&state, &jumbo());
    b.feed(WindowEvent::Revert);
    b.feed(WindowEvent::Rebooted);
    assert_eq!(b.window, Window::Clean);
}

#[test]
fn another_unit_is_not_put_back_to_this_ones_state() {
    let mut b = Bench::new();
    b.stage(&switch(false, LoopMode::Off, true), &jumbo());
    b.feed(WindowEvent::Unit("aa:bb:cc:00:00:01"));
    assert!(b.window.undo().is_some());
    b.feed(WindowEvent::Unit("aa:bb:cc:00:00:02"));
    assert!(b.window.undo().is_none());
}

#[test]
fn enforcement_saves_and_retries_like_a_confirm() {
    let mut b = Bench::new();
    assert_eq!(b.feed(WindowEvent::Enforced), Some(WindowAction::Save));
    b.feed(WindowEvent::Saved(false));
    assert!(matches!(b.window, Window::SaveOwed { .. }));
    // The operator's own save settles it too.
    b.feed(WindowEvent::Saved(true));
    assert_eq!(b.window, Window::Clean);
    // And a failed one with nothing owed owes nothing.
    b.feed(WindowEvent::Saved(false));
    assert_eq!(b.window, Window::Clean);
}
