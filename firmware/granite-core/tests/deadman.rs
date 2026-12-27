//! The static-address dead-man (`granite_core::deadman`).

use granite_core::config::{IpMode, NetCfg};
use granite_core::deadman::{
    DeadMan, DeadManAction, DeadManEvent, Disarmed, Rule, Seen, step,
};

const HOUR_MS: u64 = 3_600_000;

fn seen(online: bool) -> Seen {
    Seen {
        rule: Rule::After(HOUR_MS),
        online,
        conn_ms: None,
    }
}

/// Run the network thread's 1 s loop from `from` to `to`, with a gateway
/// that answers or not. Gives back the state and when it fired.
fn run(mut s: DeadMan, seen: Seen, answers: bool, from: u64, to: u64) -> (DeadMan, Option<u64>) {
    let mut fired = None;
    let mut now = from;
    while now <= to {
        let (next, action) = step(s, DeadManEvent::Tick(seen), now);
        s = next;
        match action {
            Some(DeadManAction::Probe) => {
                s = step(s, DeadManEvent::Probed { answered: answers }, now).0;
            }
            Some(DeadManAction::StartDhcp) => {
                assert_eq!(fired, None, "fires once");
                fired = Some(now);
            }
            None => {}
        }
        now += 1_000;
    }
    (s, fired)
}

#[test]
fn a_silent_gateway_fires_after_the_limit() {
    let (s, fired) = run(DeadMan::new(), seen(true), false, 5_000, 2 * HOUR_MS);
    assert!(s.fired());
    assert_eq!(fired, Some(5_000 + HOUR_MS));
}

#[test]
fn an_answering_gateway_never_fires() {
    let (s, fired) = run(DeadMan::new(), seen(true), true, 0, 3 * HOUR_MS);
    assert!(!s.fired());
    assert_eq!(fired, None);
}

/// A cable out for longer than the limit, then one failed ping.
#[test]
fn time_without_a_link_does_not_count() {
    let (s, _) = run(DeadMan::new(), seen(true), true, 0, 60_000);
    let back = 3 * HOUR_MS;
    let (s, fired) = run(s, seen(false), false, 61_000, back - 1_000);
    assert_eq!(s, DeadMan::Disarmed(Disarmed::NoLink));
    assert_eq!(fired, None);
    let (s, fired) = run(s, seen(true), false, back, back + HOUR_MS - 1_000);
    assert_eq!(fired, None, "the hour starts at link-up");
    let (_, fired) = run(s, seen(true), false, back + HOUR_MS, back + HOUR_MS);
    assert_eq!(fired, Some(back + HOUR_MS));
}

#[test]
fn a_new_configuration_arms_it_again() {
    let (s, _) = run(DeadMan::new(), seen(true), false, 0, HOUR_MS);
    assert!(s.fired());
    let (s, action) = step(s, DeadManEvent::Config, HOUR_MS + 1);
    assert_eq!((s.fired(), action), (false, None));
    let start = HOUR_MS + 1_000;
    let (s, fired) = run(s, seen(true), false, start, start + HOUR_MS);
    assert!(s.fired());
    assert_eq!(fired, Some(start + HOUR_MS));
}

#[test]
fn fired_stays_through_a_link_that_goes_away() {
    let (s, _) = run(DeadMan::Fired, seen(false), false, 0, 10_000);
    let (s, fired) = run(s, seen(true), false, 11_000, 3 * HOUR_MS);
    assert!(s.fired());
    assert_eq!(fired, None, "dhcp is not asked for twice");
}

#[test]
fn a_connection_is_a_sign_of_life() {
    let (s, _) = run(DeadMan::new(), seen(true), false, 0, HOUR_MS - 10_000);
    let with_conn = Seen {
        conn_ms: Some(HOUR_MS - 9_000),
        ..seen(true)
    };
    let (s, fired) = run(s, with_conn, false, HOUR_MS - 9_000, 2 * HOUR_MS - 10_000);
    assert_eq!(fired, None);
    let (_, fired) = run(s, with_conn, false, 2 * HOUR_MS - 9_000, 2 * HOUR_MS);
    assert_eq!(fired, Some(2 * HOUR_MS - 9_000));
    // One from before the link came up is not evidence of anything.
    let old = Seen {
        conn_ms: Some(1),
        ..seen(true)
    };
    let (s, _) = step(DeadMan::new(), DeadManEvent::Tick(old), 9_000);
    assert!(matches!(s, DeadMan::Armed { alive_ms: 9_000, .. }));
}

#[test]
fn a_short_limit_still_takes_two_probes() {
    let short = Seen {
        rule: Rule::After(10_000),
        ..seen(true)
    };
    let (_, fired) = run(DeadMan::new(), short, false, 0, 200_000);
    assert_eq!(fired, Some(61_000));
}

#[test]
fn what_keeps_it_disarmed() {
    let mut cfg = NetCfg {
        ip_mode: IpMode::Static,
        t_deadman_s: 60,
        ..NetCfg::default()
    };
    assert_eq!(Rule::of(&cfg, true), Rule::After(60_000));
    assert_eq!(Rule::of(&cfg, false), Rule::Never(Disarmed::NoGateway));
    cfg.ip_mode = IpMode::Dhcp;
    assert_eq!(Rule::of(&cfg, true), Rule::Never(Disarmed::Dhcp));
    cfg.t_deadman_s = 0;
    assert_eq!(Rule::of(&cfg, true), Rule::Never(Disarmed::Off));
    let off = Seen {
        rule: Rule::of(&cfg, true),
        ..seen(true)
    };
    assert_eq!(
        step(DeadMan::new(), DeadManEvent::Tick(off), 5),
        (DeadMan::Disarmed(Disarmed::Off), None)
    );
}
