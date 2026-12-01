//! A unit expander that resets or browns out *mid-run*, which is what
//! the PP-48 bench saw on 2026-11-30 / 12-01.
//!
//! Both unit boards' TCA6424As lost their configuration while they went
//! on answering. At the part's defaults every pin is an input, so each
//! slot's OFF line fell to its 100k pull-down (rail on) and RUNOFF with
//! it (module running), while the plane kept writing OFF into output
//! registers that drove nothing: `power_off` answered "rail cut" and
//! logged "slot off 0" with 48 V on the slot and the module idling at
//! about 2 W. The plane only looked at the configuration registers at
//! discovery and after an I2C error, and neither happened.
//!
//! What it does now is in `src/expander_watch.rs`: read Configuration
//! Port 0-2 back once a second per unit, and once more as soon as a
//! slot that is intended off reads PGD high.

#![cfg(feature = "sim")]

use granite_proto::{Command, EventKind, ResultCode, SlotStatus, UnitStatus};
use plane_logic::drivers::expander::{self, Out};
use plane_logic::expander_watch::EXP_CHECK_MS;
use plane_logic::sim::Sim;

/// A plane with one populated unit, settled, with every event it raised
/// on the way up acknowledged: discovery finds the fake expander at its
/// hardware defaults and raises `unit_reset_seen` of its own, which
/// would otherwise be the one the tests are looking for.
fn settled() -> Sim {
    let mut sim = Sim::with_units(1);
    sim.boot();
    sim.advance(2_000);
    ack(&mut sim);
    sim
}

/// Acknowledge every event the plane holds.
fn ack(sim: &mut Sim) {
    if let Some(last) = sim.events().last().map(|e| e.seq) {
        sim.ev_ack(last);
    }
    assert!(sim.events().is_empty(), "the ring is clear");
}

/// The log ring as text, oldest first.
fn log_lines(sim: &Sim) -> Vec<Vec<u8>> {
    sim.plane.log().iter().map(|l| l.text().to_vec()).collect()
}

/// How often a line is in the ring.
fn count_line(sim: &Sim, text: &[u8]) -> usize {
    log_lines(sim).iter().filter(|l| l.as_slice() == text).count()
}

#[test]
fn the_periodic_read_back_catches_an_expander_that_reset() {
    let mut sim = settled();
    assert!(!sim.saw(EventKind::UnitResetSeen));

    // Both slots are on, so the reset changes nothing a slot's PGD can
    // show: the periodic read-back is the only thing that can notice.
    assert!(sim.plane.slot(0).unwrap().status.contains(SlotStatus::PGD));
    // Discovery found the fake expander at its defaults and said so,
    // so what this test is after is the *second* line.
    let said = count_line(&sim, b"unit reset seen 0");
    sim.unit(0).reset_expander();
    assert_eq!(sim.unit(0).expander.config, expander::CONFIG_RESET);

    sim.advance(EXP_CHECK_MS + 100);
    assert_eq!(
        sim.unit(0).expander.config,
        expander::CONFIG_BYTES,
        "the plane wrote the configuration registers again"
    );
    assert!(sim.saw(EventKind::UnitResetSeen), "and said so: {:?}", sim.events());
    assert!(
        sim.plane
            .unit(0)
            .unwrap()
            .status
            .contains(UnitStatus::RESET_SEEN)
    );
    assert_eq!(count_line(&sim, b"unit reset seen 0"), said + 1, "once");
}

#[test]
fn the_read_back_puts_an_off_slot_back_off() {
    let mut sim = settled();
    assert_eq!(
        sim.ctrl_now(1, &[Command::Enable { slot: 0, on: false }]),
        ResultCode::Ok
    );
    sim.advance(500);
    assert!(!sim.fake_slot(0).pgd, "the rail is cut");
    ack(&mut sim);

    // The expander forgets its configuration: slot 0's OFF line is an
    // input again and its rail comes back, which is the bench's
    // "powered while the state says off".
    sim.unit(0).reset_expander();
    // One step with nothing else: the pull-down switches the slot on,
    // because the OFF line is an input again.
    sim.dev.bus.advance(50, false);
    assert!(sim.fake_slot(0).pgd, "the pull-down switched the slot on");

    sim.advance(EXP_CHECK_MS + 100);
    assert!(sim.saw(EventKind::UnitResetSeen));
    assert_eq!(sim.unit(0).expander.config, expander::CONFIG_BYTES);
    assert!(sim.plane.intended().off(0), "the intended state never moved");
    assert!(
        sim.unit(0)
            .expander
            .asserted(expander::out_line(false, Out::Off)),
        "and the OFF line is driven again"
    );
    assert!(!sim.fake_slot(0).pgd, "so the rail is cut again");
    // The hold of ADR 0002 decision 7d comes back with it.
    assert!(
        sim.unit(0)
            .expander
            .asserted(expander::out_line(false, Out::Lclr))
    );
}

#[test]
fn pgd_on_a_slot_that_is_off_reads_the_configuration_back_at_once() {
    let mut sim = settled();
    assert_eq!(
        sim.ctrl_now(1, &[Command::Enable { slot: 0, on: false }]),
        ResultCode::Ok
    );
    sim.advance(500);

    // CTRL 0x4D configures every unit, which puts the *periodic*
    // read-back a full second out: anything the plane notices inside
    // the next three cycles came from the PGD symptom and from nothing
    // else.
    assert_eq!(sim.ctrl_now(2, &[Command::ResetExpanders]), ResultCode::Ok);
    sim.advance(100);
    ack(&mut sim);

    sim.unit(0).reset_expander();
    sim.advance(150);
    assert!(
        sim.saw(EventKind::UnitResetSeen),
        "three cycles, not a second: {:?}",
        sim.events()
    );
    assert_eq!(sim.unit(0).expander.config, expander::CONFIG_BYTES);
    assert!(!sim.fake_slot(0).pgd, "the rail is cut again");
}

#[test]
fn a_rail_that_stays_up_with_the_configuration_intact_is_logged_once() {
    let mut sim = settled();
    // Slot 0's OFF line takes its write and drives nothing: a wedged
    // pin, a shorted gate, a broken trace. The configuration registers
    // read back correctly, so this is not a unit reset and
    // re-configuring would fix nothing - all the plane can do is say
    // so.
    let off = expander::out_line(false, Out::Off);
    sim.unit(0).expander.wedged |= 1 << off;
    assert_eq!(
        sim.ctrl_now(1, &[Command::Enable { slot: 0, on: false }]),
        ResultCode::Ok
    );

    sim.advance(2_000);
    assert!(sim.fake_slot(0).pgd, "the wedged line leaves the rail up");
    assert_eq!(sim.unit(0).expander.config, expander::CONFIG_BYTES);
    assert!(!sim.saw(EventKind::UnitResetSeen), "nothing reset");
    assert_eq!(count_line(&sim, b"powered while off 0"), 1);

    // And it stays at one line: the ring holds eight, and a condition
    // that lasts is not worth saying at 20 Hz.
    sim.advance(5_000);
    assert_eq!(count_line(&sim, b"powered while off 0"), 1);

    // The slot back on clears it, so a second occurrence is said again.
    assert_eq!(
        sim.ctrl_now(2, &[Command::Enable { slot: 0, on: true }]),
        ResultCode::Ok
    );
    sim.advance(500);
    assert_eq!(count_line(&sim, b"powered while off 0"), 1);
}

#[test]
fn a_healthy_plane_neither_logs_nor_reconfigures() {
    let mut sim = settled();
    let lines = log_lines(&sim);
    let config = sim.unit(0).expander.config;
    let output = sim.unit(0).expander.output;

    // Thirty seconds: six hundred poll cycles and thirty read-backs.
    sim.advance(30_000);

    assert_eq!(log_lines(&sim), lines, "nothing new in the ring");
    assert!(!sim.saw(EventKind::UnitResetSeen));
    assert_eq!(sim.unit(0).expander.config, config, "untouched");
    assert_eq!(sim.unit(0).expander.output, output, "untouched");
}
