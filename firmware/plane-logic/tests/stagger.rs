//! A plane-level stagger owns the slots that wait their turn in it
//! (CTRL 0x4B, `plane_logic::sequencer::Phase::WaitStagger`).
//!
//! It has them switched off and is going to switch them on, so a command
//! that says otherwise in between is a conflict like any other, and
//! `abort` is what takes a slot out.

#![cfg(feature = "sim")]

use granite_proto::{
    Command, Escalate, EventKind, EventTarget, IndexBitmap, ResultCode, SequenceState, SlotStatus,
};
use plane_logic::drivers::expander::{self, Out};
use plane_logic::sim::Sim;

fn driven_off(sim: &mut Sim, slot: u8) -> bool {
    let (unit, b) = ((slot / 2) as usize, slot % 2 == 1);
    sim.unit(unit)
        .expander
        .asserted(expander::out_line(b, Out::Off))
}

/// Two units, all four slots in a stagger of 1 s; slot 0 is on already
/// and slots 1-3 wait.
fn waiting() -> Sim {
    let mut sim = Sim::with_units(2);
    sim.boot();
    sim.fast_led(100, 500);
    sim.advance(2_000);
    let slots = IndexBitmap::NONE.plus(0).plus(1).plus(2).plus(3);
    assert_eq!(
        sim.ctrl_now(
            1,
            &[Command::StaggerOn {
                slots,
                delay_ms: 1_000
            }]
        ),
        ResultCode::Accepted
    );
    sim.advance(1_200);
    assert!(!driven_off(&mut sim, 0));
    assert!((1..4).all(|slot| driven_off(&mut sim, slot)));
    sim
}

#[test]
fn a_slot_that_waits_its_turn_is_busy() {
    let mut sim = waiting();
    let commands = [
        Command::Enable { slot: 3, on: false },
        Command::Enable { slot: 3, on: true },
        Command::PowerCycle {
            slot: 3,
            off_delay_s: 1,
            press_if_dark: true,
            led_timeout_s: 1,
        },
        Command::NodeOn {
            slot: 3,
            led_timeout_s: 1,
        },
        Command::NodeOff {
            slot: 3,
            timeout_s: 0,
            escalate: Escalate::CutRail,
        },
    ];
    for (i, command) in commands.into_iter().enumerate() {
        assert_eq!(
            sim.ctrl_now(10 + i as u8, &[command]),
            ResultCode::Conflict,
            "{command:?}"
        );
    }
    assert_eq!(sim.plane.sequence_state(3), SequenceState::OffWait);
    assert!(
        sim.plane
            .slot(3)
            .unwrap()
            .status
            .contains(SlotStatus::SEQUENCE_RUNNING)
    );

    // The slot that had its turn is free, and `off` holds there.
    assert_eq!(
        sim.ctrl_now(20, &[Command::Enable { slot: 0, on: false }]),
        ResultCode::Ok
    );
    sim.advance(5_000);
    assert!(driven_off(&mut sim, 0), "the stagger is done with it");
    assert!((1..4).all(|slot| !driven_off(&mut sim, slot)));
    assert_eq!(sim.result(1), Some(ResultCode::Ok));
    // The slots end as they were: the outcome is the plane's own.
    assert_eq!(sim.plane.sequence_state(3), SequenceState::Idle);
    assert!(
        !sim.events()
            .iter()
            .any(|e| e.kind == EventKind::SequenceDone && e.target != EventTarget::Plane)
    );
}

#[test]
fn an_abort_takes_the_slot_out_and_leaves_it_off() {
    let mut sim = waiting();
    assert_eq!(
        sim.ctrl_now(2, &[Command::AbortSequence { slot: 2 }]),
        ResultCode::Ok
    );
    assert_eq!(
        sim.ctrl_now(3, &[Command::Enable { slot: 2, on: false }]),
        ResultCode::Ok,
        "it takes commands again"
    );
    sim.advance(5_000);
    assert!(driven_off(&mut sim, 2), "and nothing switches it on");
    assert!(!driven_off(&mut sim, 1) && !driven_off(&mut sim, 3));
    assert_eq!(sim.result(1), Some(ResultCode::Ok), "the rest went on");
}

#[test]
fn a_reset_of_the_expanders_does_not_end_a_stagger() {
    let mut sim = waiting();
    assert_eq!(sim.ctrl_now(2, &[Command::ResetExpanders]), ResultCode::Ok);
    sim.unit(1).reset_expander();
    sim.advance(6_000);
    assert!((0..4).all(|slot| !driven_off(&mut sim, slot)));
    assert_eq!(sim.result(1), Some(ResultCode::Ok));
}

#[test]
fn a_release_the_part_refuses_is_tried_again() {
    let mut sim = waiting();
    let off = expander::out_line(true, Out::Off);
    sim.unit(0).expander.refuse_line(off, 5);
    sim.advance(6_000);
    assert!((0..4).all(|slot| !driven_off(&mut sim, slot)));
    assert_eq!(sim.result(1), Some(ResultCode::Ok));
}

#[test]
fn a_slot_that_cannot_be_switched_on_fails_the_stagger_and_not_the_others() {
    let mut sim = waiting();
    let off = expander::out_line(true, Out::Off);
    sim.unit(0).expander.refuse_line(off, u16::MAX);
    sim.advance(10_000);
    assert!(driven_off(&mut sim, 1));
    assert!(!driven_off(&mut sim, 2) && !driven_off(&mut sim, 3));
    assert_eq!(sim.result(1), Some(ResultCode::Failed));
    sim.unit(0).expander.refuse_writes = 0;
    sim.advance(5_000);
    assert!(driven_off(&mut sim, 1), "it does not come on later");
}
