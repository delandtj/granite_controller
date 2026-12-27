//! Reachability of a block switch (`granite_core::switch::reach`).

use granite_core::modbus_map::fault_bits::{SWITCH_UNREACHABLE, SWITCH_UNSUPPORTED};
use granite_core::switch::reach::{
    Ask, Failure, Link, Page, Reach, ReachAction, ReachEvent, WriteBlock, other_address, step,
    with_login,
};
use granite_core::switch::{DesiredIp, DesiredIpMode};

fn feed(mut s: Reach, events: &[ReachEvent]) -> (Reach, Vec<ReachAction>) {
    let mut said = Vec::new();
    for event in events {
        let (next, action) = step(s, *event, 1_000);
        s = next;
        said.extend(action);
    }
    (s, said)
}

const NO_ANSWER: ReachEvent = ReachEvent::Failed(Page::Info, Failure::NoAnswer);

fn verified(wrong_unit: bool) -> ReachEvent {
    ReachEvent::Identified {
        wrong_unit,
        verified: true,
    }
}

fn up() -> Reach {
    feed(
        Reach::off(),
        &[
            ReachEvent::Fresh,
            verified(false),
            ReachEvent::Read(Page::Info),
        ],
    )
    .0
}

/// The first half of the audit's F3: `reachable` was false from the
/// start, so the third failure changed nothing and raised nothing.
#[test]
fn a_switch_dead_since_boot_raises_the_fault() {
    let (s, said) = feed(Reach::off(), &[ReachEvent::Fresh, NO_ANSWER, NO_ANSWER]);
    assert_eq!((s.fault_bits(), said.len()), (0, 0));
    let (s, said) = feed(s, &[NO_ANSWER]);
    assert_eq!(s.fault_bits(), SWITCH_UNREACHABLE);
    assert_eq!(said, [ReachAction::Unreachable]);
    let (s, said) = feed(s, &[NO_ANSWER, NO_ANSWER]);
    assert!(said.is_empty(), "said once");
    let (s, said) = feed(s, &[ReachEvent::Read(Page::Info)]);
    assert_eq!(said, [ReachAction::Reachable]);
    assert_eq!(s.fault_bits(), 0);
}

/// The second half: turning the section off raised "unreachable".
#[test]
fn a_disabled_switch_has_no_faults() {
    let (s, said) = feed(up(), &[ReachEvent::Disabled]);
    assert_eq!((s.fault_bits(), said.len()), (0, 0));
    let (lost, _) = feed(up(), &[NO_ANSWER, NO_ANSWER, NO_ANSWER, verified(true)]);
    assert_eq!(lost.fault_bits(), SWITCH_UNREACHABLE | SWITCH_UNSUPPORTED);
    let (s, _) = feed(lost, &[ReachEvent::Disabled]);
    assert_eq!(s.fault_bits(), 0);
    let (s, said) = feed(s, &[NO_ANSWER, ReachEvent::Read(Page::Info)]);
    assert_eq!((s.link, said.len()), (Link::Off, 0));
}

#[test]
fn mismatch_and_unsupported_do_not_clear_each_other() {
    let read_only = |wrong_unit| ReachEvent::Identified {
        wrong_unit,
        verified: false,
    };
    let (s, _) = feed(up(), &[read_only(true)]);
    assert_eq!(s.write_block(), Some(WriteBlock::WrongUnit));
    // The right unit now, still one without a profile.
    let (s, _) = feed(s, &[read_only(false)]);
    assert_eq!(s.fault_bits(), SWITCH_UNSUPPORTED);
    assert_eq!(s.write_block(), Some(WriteBlock::ReadOnly));
    // A profile, but the wrong unit.
    let (s, _) = feed(s, &[verified(true)]);
    assert_eq!(s.fault_bits(), SWITCH_UNSUPPORTED);
    let (s, _) = feed(s, &[verified(false)]);
    assert_eq!((s.fault_bits(), s.write_block()), (0, None));
}

/// A good `info.cgi` does not vouch for a statistics page that does not
/// parse; the page itself does.
#[test]
fn a_bad_page_stands_until_that_page_parses() {
    let bad = ReachEvent::Failed(Page::Stats, Failure::Unreadable);
    let (s, _) = feed(up(), &[bad]);
    assert_eq!(s.write_block(), Some(WriteBlock::BadPage(Page::Stats)));
    let (s, _) = feed(s, &[verified(false), ReachEvent::Read(Page::Info)]);
    assert!(s.fw_unknown());
    let (s, _) = feed(s, &[ReachEvent::Read(Page::Stats)]);
    assert_eq!((s.fault_bits(), s.write_block()), (0, None));
}

#[test]
fn nothing_is_written_before_the_unit_is_known() {
    let (s, _) = feed(up(), &[ReachEvent::Fresh]);
    assert_eq!(s.write_block(), Some(WriteBlock::NotRead));
    assert_eq!(Reach::off().write_block(), Some(WriteBlock::Off));
}

#[test]
fn the_backoff_doubles_and_a_success_ends_it() {
    let mut s = up();
    let mut waits = Vec::new();
    for _ in 0..7 {
        s = step(s, NO_ANSWER, 0).0;
        if let Link::Up(t) | Link::Lost(t) = s.link {
            waits.push(t.retry_at_ms / 1000);
        }
    }
    assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60]);
    assert!(!s.may_try(59_999) && s.may_try(60_000));
    s = step(s, ReachEvent::Read(Page::Info), 0).0;
    assert!(s.may_try(0));
    // A web server that answers rubbish is not waited for.
    s = step(s, ReachEvent::Failed(Page::Stats, Failure::Other), 0).0;
    assert!(s.may_try(0) && s.fails() == 1);
}

#[test]
fn a_planned_address_is_tried_both_ways() {
    let ip = DesiredIp {
        mode: DesiredIpMode::Static,
        addr: "10.0.0.5/24".into(),
        gw: "10.0.0.1".into(),
    };
    let other = |current: &str| other_address(current, "10.0.0.2", Some(&ip));
    assert_eq!(other("10.0.0.2").as_deref(), Some("10.0.0.5"));
    assert_eq!(other("10.0.0.5").as_deref(), Some("10.0.0.2"));
    assert_eq!(other_address("10.0.0.2", "10.0.0.2", None), None);
    assert_eq!(other_address("10.0.0.5", "10.0.0.5", Some(&ip)), None);
}

/// A web server that serves pages to a session and else the login page.
struct Cgi {
    logged_in: bool,
    accepts: bool,
    asked: Vec<Ask>,
}

impl Cgi {
    fn send(&mut self, ask: Ask) -> Result<bool, ()> {
        self.asked.push(ask);
        if ask == Ask::Login {
            self.logged_in = self.accepts;
        }
        Ok(!self.logged_in)
    }
}

#[test]
fn an_expired_session_logs_in_again_once() {
    let mut cgi = Cgi {
        logged_in: true,
        accepts: true,
        asked: vec![],
    };
    assert_eq!(with_login(|a| cgi.send(a)), Ok(true));
    assert_eq!(cgi.asked, [Ask::Page]);
    cgi.logged_in = false;
    cgi.asked.clear();
    assert_eq!(with_login(|a| cgi.send(a)), Ok(true));
    assert_eq!(cgi.asked, [Ask::Page, Ask::Login, Ask::Page]);
}

#[test]
fn wrong_credentials_are_tried_once() {
    let mut cgi = Cgi {
        logged_in: false,
        accepts: false,
        asked: vec![],
    };
    assert_eq!(with_login(|a| cgi.send(a)), Ok(false));
    assert_eq!(cgi.asked, [Ask::Page, Ask::Login, Ask::Page]);
}

/// The worker follows the address in the op, so an undo is followed back
/// to where the switch was, whatever the section says by then.
#[test]
fn an_address_op_says_where_the_switch_goes() {
    use granite_core::switch::{
        IpCfg, Layout, Protected, SwitchDesired, SwitchState, plan, undo,
    };
    let at = |ip: &str| SwitchState {
        ip: Some(IpCfg {
            dhcp: false,
            ip: ip.into(),
            netmask: "255.255.255.0".into(),
            gateway: "10.0.0.1".into(),
        }),
        ..SwitchState::default()
    };
    let desired = SwitchDesired {
        ip: Some(DesiredIp {
            mode: DesiredIpMode::Static,
            addr: "10.0.0.5/24".into(),
            gw: "10.0.0.1".into(),
        }),
        ..SwitchDesired::default()
    };
    let layout = Layout::widest();
    let made = plan(layout, &at("10.0.0.2"), &desired, &Protected::none());
    assert_eq!(made.ops[0].new_address(), Some("10.0.0.5"));
    let back = undo(layout, &at("10.0.0.5"), &at("10.0.0.2"), &desired);
    assert_eq!(back.ops[0].new_address(), Some("10.0.0.2"));
}
