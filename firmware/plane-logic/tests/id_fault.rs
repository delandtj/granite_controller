//! The module ID as the condition for a slot carrying power
//! (ADR 0002 decision 7e; `plane_logic::id_guard`,
//! docs/pm-interface.md "Lost contact").
//!
//! The property these tests are about: OV_KILL, PGOOD and RUN all read
//! "good" when a module's contact opens, so the ID divider is the only
//! line that reveals it. A slot whose ID reads open, shorted or out of
//! the ID table is therefore never switched on, and one that is on is
//! switched off - after a debounce, so that a single bad count never
//! takes a running node away, and never on an I2C error, which says
//! nothing about the module at all.

#![cfg(feature = "sim")]

use granite_proto::{Command, Escalate, EventKind, ResultCode, SlotStatus};
use plane_logic::drivers::expander::{self, Out};
use plane_logic::drivers::idadc;
use plane_logic::id_guard::{BAD_READS_TO_CUT, IdVerdict};
use plane_logic::sim::Sim;

/// A count the ID table has no module at: halfway between the 10k and
/// the 22k entry, which the plane once reported as one of them.
const OUT_OF_TABLE: u16 = (2_047 + 2_815) / 2;

/// True while slot `slot`'s OFF line is asserted on its expander.
fn off_asserted(sim: &mut Sim, slot: u8) -> bool {
    let (unit, b) = ((slot / 2) as usize, slot % 2 == 1);
    sim.unit(unit)
        .expander
        .asserted(expander::out_line(b, Out::Off))
}

/// True while the log ring holds a line with this text.
fn logged(sim: &Sim, text: &str) -> bool {
    sim.plane
        .log()
        .iter()
        .any(|line| line.text() == text.as_bytes())
}

/// A booted plane with one populated unit, settled so every host LED is
/// steady and both slots have been identified.
fn settled() -> Sim {
    let mut sim = Sim::with_units(1);
    sim.boot();
    sim.fast_led(100, 500);
    sim.advance(2_000);
    for slot in 0..2u8 {
        assert_eq!(
            sim.plane.slot_id(slot).verdict(),
            IdVerdict::Valid,
            "slot {slot} starts with a module the table knows"
        );
    }
    sim
}

/// The same, with slot 0 switched off and its ID set to `counts`.
fn off_with_id(counts: u16) -> Sim {
    let mut sim = settled();
    assert_eq!(
        sim.ctrl_now(1, &[Command::Enable { slot: 0, on: false }]),
        ResultCode::Ok
    );
    sim.fake_slot(0).adc.counts = counts;
    sim.fake_slot(0).module = false;
    sim.advance(2_000);
    assert!(off_asserted(&mut sim, 0));
    assert!(
        sim.plane
            .slot(0)
            .unwrap()
            .status
            .contains(SlotStatus::ID_FAULT)
    );
    sim
}

#[test]
fn an_empty_slot_is_not_switched_on() {
    let mut sim = off_with_id(idadc::FULL_SCALE);
    assert!(!sim.plane.slot(0).unwrap().status.contains(SlotStatus::PRESENT));

    // Every way of asking for the rail is refused, and with the code
    // the controller reads as "absent".
    assert_eq!(
        sim.ctrl_now(2, &[Command::Enable { slot: 0, on: true }]),
        ResultCode::NotPresent
    );
    assert_eq!(
        sim.ctrl_now(3, &[Command::NodeOn {
            slot: 0,
            led_timeout_s: 5
        }]),
        ResultCode::NotPresent
    );
    assert_eq!(
        sim.ctrl_now(
            4,
            &[Command::PowerCycle {
                slot: 0,
                off_delay_s: 1,
                press_if_dark: true,
                led_timeout_s: 5,
            }]
        ),
        ResultCode::NotPresent
    );

    sim.advance(1_000);
    assert!(off_asserted(&mut sim, 0), "the rail never came on");
    assert!(logged(&sim, "id fault, on refused 0"), "and the ring says so");
    // The other half of the same unit is untouched.
    assert!(!off_asserted(&mut sim, 1));
    assert!(sim.fake_slot(1).pgd);
}

#[test]
fn an_id_out_of_the_table_is_not_switched_on_either() {
    let mut sim = off_with_id(OUT_OF_TABLE);
    // It is not "empty": something answers on the divider. It is just
    // not a module the table describes.
    assert!(
        sim.plane
            .slot(0)
            .unwrap()
            .status
            .contains(SlotStatus::PRESENT)
    );
    assert_eq!(sim.plane.slot(0).unwrap().module_id_raw, OUT_OF_TABLE);
    assert_eq!(sim.plane.slot_id(0).verdict(), IdVerdict::Invalid);

    assert_eq!(
        sim.ctrl_now(2, &[Command::Enable { slot: 0, on: true }]),
        ResultCode::NotPresent
    );
    sim.advance(1_000);
    assert!(off_asserted(&mut sim, 0));

    // A module of the table in the same slot, and the plane lets it on
    // again: the rule is about the reading, not about the slot.
    sim.fake_slot(0).adc.counts = idadc::table_counts(22_000);
    sim.fake_slot(0).module = true;
    sim.advance(2_000);
    assert_eq!(sim.plane.slot_id(0).verdict(), IdVerdict::Valid);
    assert!(
        !sim.plane
            .slot(0)
            .unwrap()
            .status
            .contains(SlotStatus::ID_FAULT)
    );
    assert_eq!(
        sim.ctrl_now(5, &[Command::Enable { slot: 0, on: true }]),
        ResultCode::Ok
    );
    sim.advance(1_000);
    assert!(!off_asserted(&mut sim, 0));
}

#[test]
fn a_running_slot_is_cut_once_the_streak_is_full() {
    let mut sim = settled();
    assert!(!off_asserted(&mut sim, 0));
    assert!(sim.fake_slot(0).pgd, "the rail is up to begin with");

    // The module's ID contact leaves the column: every other line still
    // reads "good".
    sim.fake_slot(0).adc.counts = idadc::FULL_SCALE;

    // The reads that confirm it come at the bus cycle, not at 1 Hz, so
    // the cut lands inside a second of the ID opening.
    let before = sim.now_ms;
    while !off_asserted(&mut sim, 0) && sim.now_ms - before < 2_000 {
        sim.tick();
    }
    let took = sim.now_ms - before;
    assert!(off_asserted(&mut sim, 0), "the slot was cut");
    assert!(took <= 1_200, "the cut took {took} ms");
    assert!(sim.plane.intended().off(0), "and the cut is the intended one");
    // The fake hardware follows the expander on the next step.
    sim.tick();
    assert!(!sim.fake_slot(0).pgd, "the rail is down");

    // The ordinary cut path, so the LCLR hold of decision 7d is up with
    // the OFF line and the slot cannot latch while it is down.
    let (unit, b) = (0usize, false);
    assert!(
        sim.unit(unit)
            .expander
            .asserted(expander::out_line(b, Out::Lclr)),
        "LCLR is held while the slot is off"
    );
    sim.advance(1_000);
    assert!(
        !sim.plane
            .slot(0)
            .unwrap()
            .status
            .contains(SlotStatus::OV_LATCHED)
    );

    // Said out loud, once, both ways.
    assert!(sim.saw(EventKind::SlotIdFault), "the controller is told");
    assert!(logged(&sim, "id fault, slot off 0"));
    assert_eq!(
        sim.events()
            .iter()
            .filter(|e| e.kind == EventKind::SlotIdFault)
            .count(),
        1,
        "and not at 20 Hz"
    );

    // The other half of the unit kept its rail.
    assert!(!off_asserted(&mut sim, 1));
    assert!(sim.fake_slot(1).pgd);
}

#[test]
fn one_read_short_of_the_streak_leaves_the_node_alone() {
    let mut sim = settled();
    assert!(!off_asserted(&mut sim, 0));

    // The ID reads open for BAD_READS_TO_CUT - 1 reads and then comes
    // back: a count that landed wrong, not a module that left.
    sim.fake_slot(0).adc.counts = idadc::FULL_SCALE;
    let mut reads = 0u8;
    while reads < BAD_READS_TO_CUT - 1 {
        sim.tick();
        let seen = sim.plane.slot_id(0).bad_reads();
        if seen > reads {
            reads = seen;
        }
        assert!(
            !off_asserted(&mut sim, 0),
            "cut after {reads} of {BAD_READS_TO_CUT} reads"
        );
    }
    assert_eq!(sim.plane.slot_id(0).bad_reads(), BAD_READS_TO_CUT - 1);
    assert!(sim.plane.slot_id(0).confirming());

    sim.fake_slot(0).adc.counts = idadc::table_counts(22_000);
    sim.advance(2_000);
    assert_eq!(sim.plane.slot_id(0).verdict(), IdVerdict::Valid);
    assert_eq!(sim.plane.slot_id(0).bad_reads(), 0, "the streak is over");
    assert!(!off_asserted(&mut sim, 0), "the node kept running");
    assert!(sim.fake_slot(0).pgd);
    assert!(!sim.saw(EventKind::SlotIdFault));
    assert!(
        !sim.plane
            .slot(0)
            .unwrap()
            .status
            .contains(SlotStatus::ID_FAULT)
    );
}

#[test]
fn an_id_adc_that_does_not_answer_cuts_nothing() {
    let mut sim = settled();
    let errors_before = sim.plane.unit(0).unwrap().segment_errors;

    // The ADC stops answering: an I2C error, not an open ID.
    sim.fake_slot(0).adc.present = false;
    sim.advance(5_000);

    assert!(
        sim.plane.unit(0).unwrap().segment_errors > errors_before,
        "the reads really did fail"
    );
    assert_eq!(
        sim.plane.slot_id(0).verdict(),
        IdVerdict::Valid,
        "the last successful read still stands"
    );
    assert_eq!(sim.plane.slot_id(0).bad_reads(), 0);
    assert!(!off_asserted(&mut sim, 0), "the node kept running");
    assert!(sim.fake_slot(0).pgd);
    assert!(!sim.saw(EventKind::SlotIdFault));
    assert!(
        !sim.plane
            .slot(0)
            .unwrap()
            .status
            .contains(SlotStatus::ID_FAULT)
    );

    // And while the ID cannot be read at all, a slot that is *off* is
    // not switched on: an unidentified module is one the plane cannot
    // supervise.
    assert_eq!(
        sim.ctrl_now(1, &[Command::Enable { slot: 1, on: false }]),
        ResultCode::Ok
    );
    sim.fake_slot(1).adc.present = false;
    sim.advance(2_000);
    assert_eq!(sim.plane.slot_id(1).verdict(), IdVerdict::Valid);
    assert_eq!(
        sim.ctrl_now(2, &[Command::Enable { slot: 1, on: true }]),
        ResultCode::Ok,
        "a verdict that stands is still a verdict"
    );
}

#[test]
fn an_empty_slot_that_came_up_on_is_taken_down() {
    // A core power loss: the backup registers are gone, so every slot
    // comes back ON at the hardware default (ADR 0002 decision 3). The
    // empty one must not stay there.
    let mut sim = Sim::with_units(1);
    sim.fake_slot(1).module = false;
    sim.fake_slot(1).adc.counts = idadc::FULL_SCALE;
    sim.fake_slot(1).pgd = true;
    sim.boot();
    sim.advance(1_000);

    assert!(off_asserted(&mut sim, 1), "the empty slot was cut");
    assert!(sim.plane.intended().off(1));
    assert!(sim.saw(EventKind::SlotIdFault));
    assert!(!off_asserted(&mut sim, 0), "the populated one is untouched");

    // And it stays down: the plane never switches it back on by itself,
    // and a controller asking is refused.
    sim.advance(5_000);
    assert!(off_asserted(&mut sim, 1));
    assert_eq!(
        sim.ctrl_now(1, &[Command::Enable { slot: 1, on: true }]),
        ResultCode::NotPresent
    );
    // Not even as part of a plane-level stagger.
    assert_eq!(
        sim.ctrl_now(
            2,
            &[Command::StaggerOn {
                slots: granite_proto::IndexBitmap::NONE.plus(0).plus(1),
                delay_ms: 100,
            }]
        ),
        ResultCode::Accepted
    );
    sim.advance(1_000);
    assert!(off_asserted(&mut sim, 1), "the stagger left it out");
    assert!(!off_asserted(&mut sim, 0), "and brought the other one back");
}

#[test]
fn a_sequence_on_the_slot_ends_when_the_id_goes() {
    let mut sim = settled();
    // A node that ignores the short press, so `node off` is still
    // running when the ID goes.
    sim.fake_slot(0).node.ignores_short_press = true;
    assert_eq!(
        sim.ctrl_now(
            1,
            &[Command::NodeOff {
                slot: 0,
                timeout_s: 10,
                escalate: Escalate::None,
            }]
        ),
        ResultCode::Accepted
    );
    sim.fake_slot(0).adc.counts = idadc::FULL_SCALE;
    // Up to a second for the 1 Hz read to notice, then the streak.
    sim.advance(2_000);

    assert!(off_asserted(&mut sim, 0), "the rail went down");
    assert_eq!(
        sim.result(1),
        Some(ResultCode::Failed),
        "the sequence was ended, not left holding a button"
    );
    assert!(
        !sim.unit(0)
            .expander
            .asserted(expander::out_line(false, Out::Pwrd)),
        "no button is left held on a node whose rail has gone"
    );
}
