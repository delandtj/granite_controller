//! Output lines whose write the expander did not take
//! (`plane_logic::outputs`).
//!
//! What a line should be follows from the plane's state, and a line the
//! part has not accepted is written again until it has: a cut is not
//! done because it was asked for, and a button is not released because
//! the plane stopped thinking about it. The one thing this must never do
//! is switch a slot on.

#![cfg(feature = "sim")]

use granite_proto::{Command, Escalate, EventKind, ResultCode, SlotStatus};
use plane_logic::drivers::expander::{self, Out};
use plane_logic::drivers::idadc;
use plane_logic::sim::Sim;

/// One populated unit, settled, both hosts up.
fn settled() -> Sim {
    let mut sim = Sim::with_units(1);
    sim.boot();
    sim.fast_led(100, 500);
    sim.advance(2_000);
    sim
}

fn driven(sim: &mut Sim, slot: u8, line: Out) -> bool {
    sim.unit(0)
        .expander
        .asserted(expander::out_line(slot == 1, line))
}

/// Refuse the next `count` writes that would move this line of slot 0.
fn refuse(sim: &mut Sim, line: Out, count: u16) {
    sim.unit(0)
        .expander
        .refuse_line(expander::out_line(false, line), count);
}

fn cut_rail(slot: u8) -> Command {
    Command::NodeOff {
        slot,
        timeout_s: 0,
        escalate: Escalate::CutRail,
    }
}

#[test]
fn a_forced_cut_is_driven_until_the_part_takes_it() {
    let mut sim = settled();
    refuse(&mut sim, Out::Off, 5);
    sim.ctrl(1, &[cut_rail(0)]);
    for _ in 0..100 {
        sim.tick();
        if sim.result(1) == Some(ResultCode::Ok) {
            break;
        }
    }
    assert_eq!(sim.result(1), Some(ResultCode::Ok));
    assert!(!sim.fake_slot(0).pgd, "Ok means the rail is off");
    assert!(driven(&mut sim, 0, Out::Off));
}

#[test]
fn a_forced_cut_that_never_lands_ends_failed() {
    let mut sim = settled();
    refuse(&mut sim, Out::Off, u16::MAX);
    sim.ctrl(1, &[cut_rail(0)]);
    sim.advance(10_000);
    assert_eq!(sim.result(1), Some(ResultCode::Failed));
    assert!(sim.saw(EventKind::SequenceFailed));
    assert!(sim.plane.unit(0).unwrap().present(), "the unit still answers");

    // The cut is still wanted, so it lands when it can.
    sim.unit(0).expander.refuse_writes = 0;
    sim.advance(100);
    assert!(driven(&mut sim, 0, Out::Off));
}

#[test]
fn a_cut_the_rail_does_not_follow_ends_failed() {
    let mut sim = settled();
    // The part takes the write and the pin does nothing.
    sim.unit(0).expander.wedged |= 1 << expander::out_line(false, Out::Off);
    sim.ctrl(1, &[cut_rail(0)]);
    sim.advance(10_000);
    assert!(sim.fake_slot(0).pgd);
    assert_eq!(sim.result(1), Some(ResultCode::Failed));
}

#[test]
fn an_id_fault_cut_is_driven_until_the_part_takes_it() {
    let mut sim = settled();
    refuse(&mut sim, Out::Off, 5);
    sim.fake_slot(0).adc.counts = idadc::FULL_SCALE;
    sim.advance(2_000);
    assert!(sim.saw(EventKind::SlotIdFault));
    assert_eq!(sim.unit(0).expander.refuse_writes, 0);
    assert!(driven(&mut sim, 0, Out::Off));
    assert!(!sim.fake_slot(0).pgd);
}

#[test]
fn a_retry_limit_cut_is_driven_until_the_part_takes_it() {
    let mut sim = settled();
    sim.config_write(&[
        granite_proto::Config::RetryPolicy(granite_proto::RetryPolicy {
            slot: 0,
            max: 1,
            window_s: 60,
            action: 0,
        }),
        granite_proto::Config::Commit,
    ]);
    refuse(&mut sim, Out::Off, 5);
    for _ in 0..2 {
        sim.fake_slot(0).glitch_pgd = true;
        sim.advance(200);
    }
    assert!(sim.saw(EventKind::RetryLimitReached));
    sim.advance(500);
    assert!(driven(&mut sim, 0, Out::Off));
}

#[test]
fn a_button_whose_release_is_refused_is_released_all_the_same() {
    for line in [Out::Pwrd, Out::Rstd] {
        let mut sim = settled();
        let press = match line {
            Out::Pwrd => Command::PressPwr { slot: 0, ms: 200 },
            _ => Command::PressRst { slot: 0, ms: 200 },
        };
        assert_eq!(sim.ctrl_now(1, &[press]), ResultCode::Accepted);
        assert!(driven(&mut sim, 0, line));
        refuse(&mut sim, line, 4);
        sim.advance(500);
        assert_eq!(sim.unit(0).expander.refuse_writes, 0);
        assert!(!driven(&mut sim, 0, line), "{line:?}");
    }
}

#[test]
fn a_switch_on_that_failed_does_not_happen_later() {
    let mut sim = settled();
    assert_eq!(
        sim.ctrl_now(1, &[Command::Enable { slot: 0, on: false }]),
        ResultCode::Ok
    );
    sim.advance(500);
    refuse(&mut sim, Out::Off, 3);
    assert_eq!(
        sim.ctrl_now(2, &[Command::Enable { slot: 0, on: true }]),
        ResultCode::Failed
    );
    sim.unit(0).expander.refuse_writes = 0;
    assert!(sim.plane.intended().off(0), "it is still a slot that is off");
    sim.advance(2_000);
    assert!(driven(&mut sim, 0, Out::Off));
    // Not when the unit is configured from scratch either.
    sim.unit(0).reset_expander();
    sim.advance(2_000);
    assert!(driven(&mut sim, 0, Out::Off));
    assert!(
        !sim.plane
            .slot(0)
            .unwrap()
            .status
            .contains(SlotStatus::ENABLED)
    );
}

#[test]
fn a_power_cycle_that_cannot_cut_leaves_the_node_alone() {
    let mut sim = settled();
    let cycle = Command::PowerCycle {
        slot: 0,
        off_delay_s: 1,
        press_if_dark: true,
        led_timeout_s: 1,
    };
    refuse(&mut sim, Out::Off, 3);
    assert_eq!(sim.ctrl_now(1, &[cycle]), ResultCode::Failed);
    sim.advance(3_000);
    assert!(!sim.plane.intended().off(0));
    assert!(!driven(&mut sim, 0, Out::Off));
    assert!(sim.fake_slot(0).node.on, "nothing happened to it");
}

#[test]
fn a_power_cycle_brings_the_rail_back_through_a_few_refused_writes() {
    let mut sim = settled();
    let cycle = Command::PowerCycle {
        slot: 0,
        off_delay_s: 1,
        press_if_dark: true,
        led_timeout_s: 1,
    };
    assert_eq!(sim.ctrl_now(1, &[cycle]), ResultCode::Accepted);
    sim.advance(500);
    refuse(&mut sim, Out::Off, 5);
    sim.advance(8_000);
    assert_eq!(sim.result(1), Some(ResultCode::Ok));
    assert!(sim.fake_slot(0).node.on);
}

#[test]
fn a_power_cycle_that_cannot_switch_on_fails_and_stays_off() {
    let mut sim = settled();
    let cycle = Command::PowerCycle {
        slot: 0,
        off_delay_s: 1,
        press_if_dark: true,
        led_timeout_s: 1,
    };
    assert_eq!(sim.ctrl_now(1, &[cycle]), ResultCode::Accepted);
    sim.advance(500);
    refuse(&mut sim, Out::Off, u16::MAX);
    sim.advance(8_000);
    assert_eq!(sim.result(1), Some(ResultCode::Failed));
    sim.unit(0).expander.refuse_writes = 0;
    sim.advance(2_000);
    assert!(driven(&mut sim, 0, Out::Off), "failed is failed");
    assert!(sim.plane.intended().off(0));
}

#[test]
fn a_host_on_a_unit_that_went_away_was_not_switched_off() {
    let mut sim = settled();
    sim.fake_slot(0).node.ignores_short_press = true;
    assert_eq!(
        sim.ctrl_now(
            1,
            &[Command::NodeOff {
                slot: 0,
                timeout_s: 5,
                escalate: Escalate::None,
            }]
        ),
        ResultCode::Accepted
    );
    sim.advance(1_000);
    sim.unit(0).powered = false;
    sim.advance(1_000);
    assert!(sim.saw(EventKind::UnitLost));
    assert_eq!(sim.result(1), Some(ResultCode::Failed), "nobody saw it go dark");
}

#[test]
fn a_latch_clear_that_was_refused_comes_down_again() {
    let mut sim = settled();
    assert_eq!(
        sim.ctrl_now(1, &[Command::ClearLatch { slot: 0 }]),
        ResultCode::Accepted
    );
    assert!(driven(&mut sim, 0, Out::Lclr));
    refuse(&mut sim, Out::Lclr, 4);
    sim.advance(500);
    assert!(!driven(&mut sim, 0, Out::Lclr));
}

#[test]
fn a_unit_fault_is_held_off_through_refused_writes() {
    let mut sim = settled();
    sim.unit(0).expander.refuse_line(expander::LINE_U_OFF, 4);
    sim.unit(0).hotswap.fault = true;
    sim.advance(1_500);
    assert!(sim.plane.unit_held_off(0));
    assert!(sim.unit(0).expander.asserted(expander::LINE_U_OFF));
}
