//! Where the plane stands with a unit (`plane_logic::unit_link`): a unit
//! that is being repaired is not polled, and what it takes to lose one.
//!
//! The bench case behind all of it (2026-12-27): unit expanders reset
//! under the noise of the core's Fly-Buck. A reset switches a slot that
//! is off on until the plane repairs it; the slot next to it, which is
//! on, must not notice.

#![cfg(feature = "sim")]

use granite_proto::{Command, EventKind, EventTarget, ResultCode, UnitStatus};
use plane_logic::drivers::expander::{self, Out};
use plane_logic::expander_watch::EXP_CHECK_MS;
use plane_logic::sim::Sim;

/// One populated unit with slot 0 off and slot 1 on, settled, its event
/// ring empty.
fn off_and_on() -> Sim {
    let mut sim = Sim::with_units(1);
    sim.boot();
    sim.fast_led(100, 500);
    sim.advance(2_000);
    assert_eq!(
        sim.ctrl_now(1, &[Command::Enable { slot: 0, on: false }]),
        ResultCode::Ok
    );
    sim.advance(1_000);
    ack(&mut sim);
    sim
}

fn ack(sim: &mut Sim) {
    if let Some(last) = sim.events().last().map(|e| e.seq) {
        sim.ev_ack(last);
    }
}

fn count_line(sim: &Sim, text: &[u8]) -> usize {
    sim.plane.log().iter().filter(|l| l.text() == text).count()
}

fn off_driven(sim: &mut Sim, slot: u8) -> bool {
    sim.unit(0)
        .expander
        .asserted(expander::out_line(slot == 1, Out::Off))
}

#[test]
fn a_repair_on_one_slot_counts_nothing_against_its_neighbour() {
    let mut sim = off_and_on();
    for round in 0..5 {
        sim.unit(0).reset_expander();
        sim.advance(1_300);
        assert!(off_driven(&mut sim, 0), "round {round}: repaired");
        assert_eq!(
            sim.plane.slot(1).unwrap().retry.count(),
            0,
            "round {round}: the healthy slot lost nothing"
        );
        assert!(
            !sim.events()
                .iter()
                .any(|e| e.target == EventTarget::Slot(1)),
            "round {round}: {:?}",
            sim.events()
        );
        ack(&mut sim);
    }
    assert!(!sim.plane.intended().off(1), "and it was never switched off");
    assert!(sim.fake_slot(1).pgd);
}

#[test]
fn a_part_that_resets_again_at_once_is_repaired_on_the_next_cycle() {
    let mut sim = off_and_on();
    sim.unit(0).reset_expander();
    sim.unit(0).expander.relapses = 1;
    // Until the first repair, which relapses.
    let from = sim.now_ms;
    while sim.unit(0).expander.relapses > 0 {
        sim.tick();
        assert!(sim.now_ms - from <= EXP_CHECK_MS + 100);
    }
    assert!(!off_driven(&mut sim, 0), "it relapsed");
    sim.advance(100);
    assert!(off_driven(&mut sim, 0), "one cycle later it is off again");
    assert!(!sim.fake_slot(0).pgd);
}

#[test]
fn a_part_that_keeps_relapsing_is_retried_without_filling_the_ring() {
    let mut sim = off_and_on();
    assert_eq!(count_line(&sim, b"slot off 0"), 1);
    sim.unit(0).reset_expander();
    sim.unit(0).expander.relapses = 12;
    sim.advance(3_000);
    let left = sim.unit(0).expander.relapses;
    assert!(left < 7, "retried well under a second apart, {left} left");
    assert!(left > 0, "and not on every cycle");
    assert!(
        !sim.plane
            .unit(0)
            .unwrap()
            .status
            .contains(UnitStatus::EXPANDER_OK),
        "a part that does not hold its configuration is not ok"
    );
    sim.advance(5_000);
    assert!(off_driven(&mut sim, 0), "it held at last");
    assert_eq!(count_line(&sim, b"unit reset again at once 0"), 1);
    assert_eq!(count_line(&sim, b"slot off 0"), 1, "the ring kept its lines");
    let events = sim.events();
    let resets = events
        .iter()
        .filter(|e| e.kind == EventKind::UnitResetSeen)
        .count();
    assert_eq!(resets, 1, "{events:?}");
    assert!(
        sim.plane
            .unit(0)
            .unwrap()
            .status
            .contains(UnitStatus::EXPANDER_OK)
    );
    assert_eq!(sim.plane.slot(1).unwrap().retry.count(), 0);
}

#[test]
fn a_unit_that_cannot_be_configured_is_lost() {
    let mut sim = off_and_on();
    // It resets and from then on takes no write: every repair fails.
    sim.unit(0).reset_expander();
    sim.unit(0).expander.refuse_writes = u16::MAX;
    sim.advance(EXP_CHECK_MS + 300);
    assert!(!sim.plane.unit(0).unwrap().present(), "not present any more");
    assert!(sim.saw(EventKind::UnitLost));
    assert_eq!(sim.plane.slot(1).unwrap().volts, 0, "no old values");

    // It still answers the probe. That is not a unit coming back.
    sim.advance(10_000);
    assert_eq!(sim.plane.unit(0).unwrap().times_lost, 1);
    assert!(!sim.saw(EventKind::UnitPresent), "{:?}", sim.events());

    sim.unit(0).expander.refuse_writes = 0;
    sim.advance(2_500);
    assert!(sim.plane.unit(0).unwrap().present());
    assert!(sim.saw(EventKind::UnitPresent));
    assert!(off_driven(&mut sim, 0), "back in its intended state");
}

#[test]
fn one_bad_configuration_read_does_not_end_a_power_cycle() {
    let mut sim = off_and_on();
    assert_eq!(
        sim.ctrl_now(
            2,
            &[Command::PowerCycle {
                slot: 1,
                off_delay_s: 3,
                press_if_dark: true,
                led_timeout_s: 2,
            }]
        ),
        ResultCode::Accepted
    );
    sim.unit(0).expander.misreads = 1;
    sim.advance(1_500);
    assert_eq!(sim.unit(0).expander.misreads, 0, "the bad read happened");
    assert_eq!(sim.result(2), Some(ResultCode::Accepted), "still running");
    sim.advance(10_000);
    assert_eq!(sim.result(2), Some(ResultCode::Ok));
    assert!(sim.fake_slot(1).node.on, "the node is back");
}

#[test]
fn a_repair_that_is_refused_a_few_times_is_not_put_off_to_the_rescan() {
    let mut sim = off_and_on();
    sim.unit(0).reset_expander();
    sim.unit(0).expander.refuse_writes = 5;
    sim.advance(EXP_CHECK_MS + 100);
    // The unit counts as lost by now, and it still acknowledges: its
    // slot is on while it should be off, so nobody waits two seconds.
    sim.advance(400);
    assert_eq!(sim.unit(0).expander.refuse_writes, 0);
    assert!(off_driven(&mut sim, 0), "repaired");
    assert!(sim.plane.unit(0).unwrap().present());
}
