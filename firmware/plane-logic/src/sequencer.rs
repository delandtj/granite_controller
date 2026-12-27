//! The slot actions of ADR 0002 decision 6 and the CTRL commands of
//! ADR 0003 (0x40-0x51).
//!
//! Every action is one per slot: a second action on a slot that is busy
//! answers [`ResultCode::Conflict`], and the outcome of one that runs is
//! an event ([`EventKind::SequenceDone`] or
//! [`EventKind::SequenceFailed`]) plus a result under the command's
//! sequence number. Nothing here sleeps: a sequence is a phase and a
//! deadline, and [`Plane::run_sequences`] moves it on every tick. That
//! is also what releases a press whose deadline has passed, whichever
//! phase set it (ADR 0002, "What an expert would ask").
//!
//! While any press is held, [`crate::plane::Plane::tick`] toggles PC6
//! PRESS_TRIG about every 200 ms. Without those edges the monostable
//! drops PRESS_EN and the photoMOS LEDs go dark about a second later, so
//! the toggling *is* the press: a firmware that stops ticking releases
//! every button on its own.

use granite_proto::{
    Escalate, EventKind, EventTarget, LedMode, ResultCode, SLOT_COUNT, SequenceState, SlotStatus,
    UNIT_COUNT, UnitStatus,
};

use crate::device::{CorePins, Devices, SegmentBus};
use crate::drivers::expander::{self, Out};
use crate::log::level;
use crate::plane::Plane;
use crate::power_up_clear;
use crate::unit_link::LinkEvent;

/// How long a press lasts when the plane picks the duration itself (the
/// wake press of `node on` and `power-cycle`, and the short press of
/// `node off`).
pub const SHORT_PRESS_MS: u32 = 300;

/// How long PWR is held when `node off` escalates (ADR 0003 0x51
/// escalate 1 and 3: "hold PWR 5 s").
pub const HOLD_PRESS_MS: u32 = 5_000;

/// How long the OV latch's clear line is held for a **commanded** clear
/// (ADR 0002 decision 6 asks for 10 ms; one tick is the shortest the bus
/// task can do and a longer clear is harmless).
///
/// The power-up clear of [`crate::power_up_clear`] holds it for its own,
/// longer [`crate::power_up_clear::LCLR_HOLD_MS`] instead, and the
/// switch-on blanking of [`crate::switch_on_blank`] for its own
/// [`crate::switch_on_blank::SWITCH_ON_BLANK_MS`]: both have to cover a
/// module's start-up, which a commanded clear on a running slot does
/// not.
pub const LCLR_PULSE_MS: u32 = 10;

/// How long after a `unit_reset` the plane judges whether the unit came
/// back \[ms\] (ADR 0002 decision 6, as amended by ADR 0005 decision 3:
/// the LM5069-2 needs no re-arming pulse, so the command releases the
/// firmware hold and waits).
///
/// Long enough for the stage's 160 ms insertion and for
/// [`crate::unit_latch::FAULT_DEBOUNCE_MS`] to fire again if the fault
/// is still there, so the result says which of the two happened.
pub const UNIT_RELEASE_MS: u32 = 1_000;

/// How long the plane waits after cutting a rail before it calls the
/// node off.
pub const CUT_SETTLE_MS: u32 = 1_000;

/// Which button a press holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// PWRD, the front panel's power contact.
    Pwr,
    /// RSTD, the reset contact.
    Rst,
}

impl Button {
    /// The expander output line of this button on half `b`.
    const fn line(self, b: bool) -> u8 {
        expander::out_line(
            b,
            match self {
                Button::Pwr => Out::Pwrd,
                Button::Rst => Out::Rstd,
            },
        )
    }
}

/// Where a slot's sequence stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Nothing runs.
    Idle,
    /// A bare press of a fixed length (CTRL 0x45 / 0x46).
    RawPress,
    /// The OV latch's clear pulse (CTRL 0x41).
    ClearLatch,
    /// Rail off, waiting out the off delay (CTRL 0x47).
    CycleOff,
    /// Rail on, waiting for the host's LED (CTRL 0x47, 0x50).
    WaitLight,
    /// Holding PWR to wake a host that stayed dark.
    PressOn,
    /// A short PWR press, on its way to [`Phase::WaitDark`] (CTRL 0x51).
    PressOff,
    /// Waiting for the host's LED to go dark (CTRL 0x51).
    WaitDark,
    /// The escalation is done; waiting out the blink window to see
    /// whether the host really went dark.
    ConfirmDark,
    /// Holding PWR for five seconds (CTRL 0x51 escalate 1 and 3).
    HoldOff,
    /// The rail is cut, settling (CTRL 0x51 escalate 2 and 3).
    CutRail,
}

/// One slot's sequence: a phase, a deadline and the parameters of the
/// command that started it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sequence {
    /// Where it stands.
    pub phase: Phase,
    /// The CTRL sequence number that owns it, for the result.
    pub cmd_seq: u8,
    /// When the current phase must end \[ms since boot\].
    pub deadline_ms: u64,
    /// The button held, if any. This is what PRESS_TRIG answers to.
    pub press: Option<Button>,
    /// How long the rail stays off in a power-cycle \[ms\].
    pub off_delay_ms: u32,
    /// How long to wait for the host's LED \[ms\].
    pub led_timeout_ms: u32,
    /// Press PWR when the host stays dark.
    pub press_if_dark: bool,
    /// What `node off` does when the host stays up.
    pub escalate: Escalate,
    /// A wake press has already been tried in this sequence.
    pub pressed_once: bool,
    /// The sequence is the plane's own and no controller command owns it:
    /// it ends without a result under [`Sequence::cmd_seq`], without an
    /// event and without touching [`Sequence::last`].
    ///
    /// Only the power-up clear of [`crate::power_up_clear`] sets this. A
    /// result would claim command sequence number 0 and have the plane
    /// deduplicate the controller's next write with that number
    /// ([`crate::events::Results::is_duplicate`]).
    pub quiet: bool,
    /// The state the link reports (SLOT 0x2D) once this ended.
    pub last: SequenceState,
}

impl Sequence {
    /// A slot with nothing running.
    pub const fn idle() -> Self {
        Sequence {
            phase: Phase::Idle,
            cmd_seq: 0,
            deadline_ms: 0,
            press: None,
            off_delay_ms: 0,
            led_timeout_ms: 0,
            press_if_dark: false,
            escalate: Escalate::None,
            pressed_once: false,
            quiet: false,
            last: SequenceState::Idle,
        }
    }

    /// True while something runs on this slot.
    pub const fn running(&self) -> bool {
        !matches!(self.phase, Phase::Idle)
    }

    /// What SLOT 0x2D reports.
    pub const fn state(&self) -> SequenceState {
        match self.phase {
            Phase::Idle => self.last,
            Phase::RawPress | Phase::PressOn | Phase::PressOff | Phase::HoldOff => {
                SequenceState::Pressing
            }
            Phase::CycleOff | Phase::WaitDark | Phase::ConfirmDark | Phase::CutRail => {
                SequenceState::OffWait
            }
            Phase::WaitLight => SequenceState::OnWait,
            Phase::ClearLatch => SequenceState::Pressing,
        }
    }
}

/// A plane-level stagger (CTRL 0x4B): every named slot off, then
/// released one by one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stagger {
    /// Slots still to release, bit per slot.
    pub remaining: u8,
    /// Delay between slots \[ms\].
    pub delay_ms: u16,
    /// When the next slot comes on.
    pub next_ms: u64,
    /// The CTRL sequence number that owns it.
    pub cmd_seq: u8,
}

/// A `unit_reset` whose verdict is not in yet (CTRL 0x4A).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitRelease {
    /// When the plane looks at U_PGD and answers the command.
    pub judge_ms: u64,
    /// The CTRL sequence number that owns it.
    pub cmd_seq: u8,
}

impl Plane {
    /// True while any slot runs a sequence, a stagger runs or a unit
    /// release waits for its verdict (STATUS 0x13).
    pub fn any_sequence_running(&self) -> bool {
        self.sequences.iter().any(Sequence::running)
            || self.stagger.is_some()
            || self.unit_releases.iter().any(Option::is_some)
    }

    /// True while any button is held: what PC6 answers to.
    pub fn any_press_running(&self) -> bool {
        self.sequences.iter().any(|s| s.press.is_some())
    }

    /// Where a slot's sequence stands (SLOT 0x2D).
    pub fn sequence_state(&self, slot: u8) -> SequenceState {
        self.sequences
            .get(slot as usize)
            .map_or(SequenceState::Idle, Sequence::state)
    }

    /// How long the plane must watch a line before it may call it
    /// steady.
    ///
    /// The LED mode comes from the 20 Hz samples and a line is only
    /// called on or off once it has held for longer than the blink
    /// window's maximum, so a 0.5 Hz breathing LED is not mistaken for
    /// off (ADR 0002, "What an expert would ask": "the LED timeout of
    /// the power-cycle sequence must be longer than that"). Every wait
    /// on an LED is therefore at least this long, whatever the command
    /// asked for, because a shorter one could only ever fail.
    pub(crate) fn led_settle_ms(&self) -> u32 {
        self.config.blink.max_period_ms as u32 + 1_000
    }

    /// A command's LED timeout, never shorter than the blink window.
    pub(crate) fn led_timeout_ms(&self, asked_s: u16) -> u32 {
        (asked_s as u32 * 1_000).max(self.led_settle_ms())
    }

    // --- the pieces every command is built from -----------------------

    /// The unit and half a slot index names.
    pub(crate) const fn split(slot: u8) -> (usize, bool) {
        ((slot / 2) as usize, slot % 2 == 1)
    }

    /// Write one expander output line and push the latch out.
    ///
    /// A write that fails leaves the latch as it was in RAM too, so the
    /// next cycle's `flush` tries again rather than believing a line it
    /// never set.
    pub(crate) fn drive<D: Devices>(&mut self, dev: &mut D, slot: u8, line: u8, on: bool) -> bool {
        let (unit, _) = Self::split(slot);
        self.drive_unit_line(dev, unit, line, on)
    }

    /// Write one expander output line of a unit.
    pub(crate) fn drive_unit_line<D: Devices>(
        &mut self,
        dev: &mut D,
        unit: usize,
        line: u8,
        on: bool,
    ) -> bool {
        if !self.channels[unit].link.writable() {
            return false;
        }
        if let Err(e) = self.mux.select(dev.bus(), unit as u8) {
            self.segment_error(dev, unit, e);
            return false;
        }
        let before = self.expanders[unit];
        let mut expander = before;
        expander.set_output(line, on);
        match expander.flush(dev.bus()) {
            Ok(()) => {
                self.expanders[unit] = expander;
                true
            }
            Err(e) => {
                // The part never took the byte, so the shadow goes back
                // to what it last accepted: the next flush then tries
                // the change again instead of believing a line it never
                // set.
                self.expanders[unit] = before;
                self.segment_error(dev, unit, e);
                false
            }
        }
    }

    /// Read the expander's output registers back and check that `line`
    /// holds `on`. The caller has the unit's channel selected (every
    /// caller comes through [`Plane::drive_unit_line`] first).
    ///
    /// This is how the plane refuses to assert RUNOFF without DISARM
    /// (ADR 0002 decision 6: "ordering enforced, never RUNOFF without
    /// DISARM"): a DISARM that does not stick is not a DISARM, and
    /// RUNOFF then never goes out.
    pub(crate) fn verify_output<D: Devices>(
        &mut self,
        dev: &mut D,
        unit: usize,
        line: u8,
        on: bool,
    ) -> bool {
        debug_assert_eq!(self.mux.selected(), Some(unit as u8));
        let mut out = [0u8; 3];
        if dev
            .bus()
            .read(
                expander::EXP_ADDR,
                &[expander::CMD_AUTO_INCREMENT | expander::REG_OUTPUT0],
                &mut out,
            )
            .is_err()
        {
            return false;
        }
        (out[(line >> 3) as usize] & (1 << (line & 7)) != 0) == on
    }

    /// Set or clear a slot's OFF, in the model, on the expander and in
    /// the backup registers.
    ///
    /// Every switch-on the plane does comes through here - `enable`,
    /// `node on`, the power-cycle's rail-on step, the stagger - so this
    /// is also where the switch-on blanking of
    /// [`crate::switch_on_blank`] asserts LCLR, before the OFF line is
    /// released (ADR 0002 decision 7c). Every *cut* comes through here
    /// too, which is why this is also where the hold of decision 7d
    /// asserts LCLR, before the OFF line is raised: a switched-off
    /// slot's module sits at about 1.2 V, its comparator runs
    /// under-supplied, and OV_KILL can go low at any moment while the
    /// slot is off and not only at the edge.
    pub(crate) fn set_slot_off<D: Devices>(&mut self, dev: &mut D, slot: u8, off: bool) -> bool {
        let (unit, b) = Self::split(slot);
        if !off && !self.slot_id[slot as usize].may_switch_on() {
            // ADR 0002 decision 7e: a slot whose module ID is open,
            // shorted or out of the ID table is never switched on. The
            // commands check this themselves so they can answer
            // NotPresent ([`Plane::switch_on_guard`]); this is the
            // backstop for every other path - the power-cycle's rail-on
            // step, the stagger, anything added later - and the reason
            // the rule cannot be bypassed by accident.
            self.note(level::WARN, "id fault, on refused", Some(slot as u32));
            return false;
        }
        if off {
            // Before OFF goes up, so there is no gap in which the
            // latch could set (ADR 0002 decision 7d). A write that
            // fails is retried by [`Plane::step_lclr_holds`] on every
            // tick for as long as the slot is off.
            self.drive(dev, slot, expander::out_line(b, Out::Lclr), true);
        } else {
            self.start_switch_on_blank(dev, slot);
        }
        self.intended.set_off(slot, off);
        self.save_intended(dev);
        let ok = self.drive(dev, slot, expander::out_line(b, Out::Off), off);
        let _ = unit;
        if ok {
            // The rail has just changed, so the LED tracking starts over
            // rather than carrying a blink across the switch.
            let lit = self.slots[slot as usize].led.lit;
            self.slots[slot as usize].led.restart(self.now_ms, lit && !off);
        }
        ok
    }

    /// Start a press on a slot, toggling PC6 at once so PRESS_EN is up
    /// before the photoMOS LED has current.
    pub(crate) fn start_press<D: Devices>(
        &mut self,
        dev: &mut D,
        slot: u8,
        button: Button,
        ms: u32,
    ) -> bool {
        let (_, b) = Self::split(slot);
        if !self.drive(dev, slot, button.line(b), true) {
            return false;
        }
        dev.pins().toggle_press_trigger();
        self.press_trig_ms = self.now_ms;
        let seq = &mut self.sequences[slot as usize];
        seq.press = Some(button);
        seq.deadline_ms = self.now_ms + ms as u64;
        true
    }

    /// Release whatever button a slot holds.
    pub(crate) fn release_press<D: Devices>(&mut self, dev: &mut D, slot: u8) {
        let Some(button) = self.sequences[slot as usize].press else {
            return;
        };
        let (_, b) = Self::split(slot);
        self.drive(dev, slot, button.line(b), false);
        self.sequences[slot as usize].press = None;
    }

    /// End a slot's sequence with a result.
    ///
    /// A `quiet` sequence (the power-up clear) belongs to no command, so
    /// it leaves the result memory, the event ring and the reported
    /// sequence state exactly as the last real command left them.
    pub(crate) fn finish<D: Devices>(&mut self, dev: &mut D, slot: u8, code: ResultCode) {
        self.release_press(dev, slot);
        let seq = &mut self.sequences[slot as usize];
        let cmd = seq.cmd_seq;
        let quiet = core::mem::take(&mut seq.quiet);
        seq.phase = Phase::Idle;
        if !quiet {
            seq.last = if code.is_ok() {
                SequenceState::Done
            } else {
                SequenceState::Failed
            };
            self.results.finish(cmd, code);
            let kind = if code.is_ok() {
                EventKind::SequenceDone
            } else {
                EventKind::SequenceFailed
            };
            self.raise(EventTarget::Slot(slot), kind);
        }
        self.slots[slot as usize].status = self.slots[slot as usize]
            .status
            .without(SlotStatus::SEQUENCE_RUNNING);
    }

    /// Drive a slot's LCLR high and begin the pulse that releases it
    /// `hold_ms` later.
    ///
    /// Both the commanded clear (CTRL 0x41, [`LCLR_PULSE_MS`]) and the
    /// power-up clear of [`crate::power_up_clear`]
    /// ([`crate::power_up_clear::LCLR_HOLD_MS`], longer) come through
    /// here, so there is one set of conflict rules and one place that
    /// releases the line. `quiet` is the plane's own clear: no result,
    /// no event (see [`Plane::finish`]).
    pub(crate) fn start_lclr_pulse<D: Devices>(
        &mut self,
        dev: &mut D,
        slot: u8,
        cmd_seq: u8,
        hold_ms: u32,
        quiet: bool,
    ) -> bool {
        let (_, b) = Self::split(slot);
        if !self.drive(dev, slot, expander::out_line(b, Out::Lclr), true) {
            return false;
        }
        self.begin(slot, cmd_seq, Phase::ClearLatch, self.now_ms + hold_ms as u64);
        self.sequences[slot as usize].quiet = quiet;
        true
    }

    /// Assert LCLR for a switch-on that is about to release OFF
    /// ([`crate::switch_on_blank`], ADR 0002 decision 7c).
    ///
    /// Two cases do nothing at all:
    ///
    /// - The OFF line is already released, so this write switches no
    ///   rail on and the module is not about to start.
    /// - The slot's latch is set (LQ, as this cycle's poll read it). The
    ///   slot then stays latched and the caller's action reports as it
    ///   always did: a latch is cleared by `clear_latch` and by the
    ///   power-up clear, by nothing else (ADR 0002 decision 7).
    ///
    /// It is not a sequence and claims no [`Phase`], so whatever the
    /// switch-on is part of runs on while the line is held.
    fn start_switch_on_blank<D: Devices>(&mut self, dev: &mut D, slot: u8) {
        let (unit, b) = Self::split(slot);
        if !self.expanders[unit].get_output(expander::out_line(b, Out::Off)) {
            return;
        }
        if self.slots[slot as usize]
            .status
            .contains(SlotStatus::TRIPPED)
        {
            return;
        }
        if self.drive(dev, slot, expander::out_line(b, Out::Lclr), true) {
            self.switch_on_blank[slot as usize].start(self.now_ms);
        } else {
            // The switch-on itself goes ahead: a slot that cannot be
            // blanked is better on and possibly latched than refused.
            self.note(level::WARN, "blank not armed", Some(slot as u32));
        }
    }

    /// True while any holder wants a slot's LCLR line up.
    ///
    /// Three of them share the one line: the clear pulse of
    /// [`Phase::ClearLatch`] (the commanded clear of CTRL 0x41 and the
    /// power-up clear of [`crate::power_up_clear`]), the switch-on
    /// blanking of [`crate::switch_on_blank`] (decision 7c) and the
    /// hold while the slot is off (decision 7d). The line is released
    /// only when none of them wants it, so the effective hold is the
    /// longest and no holder ever cuts another short.
    pub(crate) fn lclr_wanted(&self, slot: u8) -> bool {
        let (unit, b) = Self::split(slot);
        self.switch_on_blank[slot as usize].active()
            || matches!(self.sequences[slot as usize].phase, Phase::ClearLatch)
            || self.expanders[unit].get_output(expander::out_line(b, Out::Off))
    }

    /// Drive a slot's LCLR low, unless another holder still wants it.
    fn release_lclr<D: Devices>(&mut self, dev: &mut D, slot: u8) {
        if self.lclr_wanted(slot) {
            return;
        }
        let (_, b) = Self::split(slot);
        self.drive(dev, slot, expander::out_line(b, Out::Lclr), false);
    }

    /// Put every slot's LCLR line where its holders want it
    /// (ADR 0002 decision 7d).
    ///
    /// The holds themselves are asserted and released where they begin
    /// and end; this is the one place that makes the line agree with
    /// them again after something else moved it or a write was lost:
    ///
    /// - a cut whose LCLR write NAKed, which would leave an off slot
    ///   with no hold at all,
    /// - a release whose write NAKed, which would leave a running slot
    ///   with its OV latch blanked,
    /// - the expander reset of CTRL 0x4D and a unit that came back at
    ///   its hardware defaults: [`Plane::intended_latch`] already asks
    ///   for the hold on every off slot, so this only has to agree.
    ///
    /// It writes nothing while the line is where it belongs, which is
    /// every cycle but the ones above.
    fn step_lclr_holds<D: Devices>(&mut self, dev: &mut D) {
        for slot in 0..SLOT_COUNT as u8 {
            let (unit, b) = Self::split(slot);
            if !self.channels[unit].link.writable() {
                continue;
            }
            let line = expander::out_line(b, Out::Lclr);
            let wanted = self.lclr_wanted(slot);
            if self.expanders[unit].get_output(line) != wanted {
                self.drive(dev, slot, line, wanted);
            }
        }
    }

    /// Begin a sequence on a slot, with the phase and deadline its first
    /// step wants.
    pub(crate) fn begin(&mut self, slot: u8, cmd_seq: u8, phase: Phase, deadline_ms: u64) {
        let seq = &mut self.sequences[slot as usize];
        *seq = Sequence {
            phase,
            cmd_seq,
            deadline_ms,
            ..Sequence::idle()
        };
        self.slots[slot as usize].status |= SlotStatus::SEQUENCE_RUNNING;
    }

    // --- the tick -----------------------------------------------------

    /// Move every running sequence on by one step.
    pub(crate) fn run_sequences<D: Devices>(&mut self, dev: &mut D) {
        for slot in 0..SLOT_COUNT as u8 {
            self.step_slot(dev, slot);
        }
        self.step_stagger(dev);
        self.step_unit_releases(dev);
        self.step_power_up_clears(dev);
        self.step_switch_on_blanks(dev);
        self.step_id_faults(dev);
        self.step_lclr_holds(dev);
    }

    /// End the switch-on blanking windows whose time is up
    /// ([`crate::switch_on_blank`], ADR 0002 decision 7c).
    ///
    /// The latch is read from this cycle's poll, so a window that ends
    /// with it set means a real overvoltage, or an OV_KILL pulse wider
    /// than [`crate::switch_on_blank::SWITCH_ON_BLANK_MS`]. Either way
    /// the slot stays latched and is reported exactly as before; the log
    /// line is the only trace the blanking leaves.
    fn step_switch_on_blanks<D: Devices>(&mut self, dev: &mut D) {
        for slot in 0..SLOT_COUNT as u8 {
            if !self.switch_on_blank[slot as usize].over(self.now_ms) {
                continue;
            }
            self.switch_on_blank[slot as usize].end();
            self.release_lclr(dev, slot);
            if self.slots[slot as usize]
                .status
                .contains(SlotStatus::TRIPPED)
            {
                self.note(level::WARN, "blank ended latched", Some(slot as u32));
            }
        }
    }

    /// Fire the power-up clear of a unit whose settle time has passed
    /// ([`crate::power_up_clear`], ADR 0002 decision 7 note of
    /// 2026-11-25).
    ///
    /// Once per U_PGD rising edge, one LCLR pulse per slot, and nothing
    /// on a unit the firmware unit latch holds off. A slot that is busy
    /// is skipped rather than deferred: a deferred pulse could clear a
    /// latch that set in the meantime, which is the one thing this must
    /// never do.
    fn step_power_up_clears<D: Devices>(&mut self, dev: &mut D) {
        for unit in 0..UNIT_COUNT {
            if !self.power_up_clear[unit].due(self.now_ms) {
                continue;
            }
            if !self.unit_present(unit) || self.unit_latch[unit].held() {
                self.power_up_clear[unit].cancel();
                continue;
            }
            for half in 0..2usize {
                if !self.power_up_clear[unit].wants(half) {
                    continue;
                }
                self.power_up_clear[unit].taken(half);
                let slot = (2 * unit + half) as u8;
                if self.sequences[slot as usize].running() {
                    self.note(level::WARN, "clear skipped, slot busy", Some(slot as u32));
                    continue;
                }
                if self.start_lclr_pulse(dev, slot, 0, power_up_clear::LCLR_HOLD_MS, true) {
                    self.note(level::INFO, "power-up latch clear", Some(slot as u32));
                } else {
                    self.note(level::ERROR, "power-up clear failed", Some(slot as u32));
                }
            }
        }
    }

    /// One slot's step.
    fn step_slot<D: Devices>(&mut self, dev: &mut D, slot: u8) {
        let seq = self.sequences[slot as usize];
        if !seq.running() {
            return;
        }
        // A press whose deadline has passed is released here, whatever
        // set it: this is the software half of the press bound.
        let due = self.now_ms >= seq.deadline_ms;
        let lit = self.slots[slot as usize].led.shows_light();

        match seq.phase {
            Phase::Idle => {}
            Phase::RawPress => {
                if due {
                    self.finish(dev, slot, ResultCode::Ok);
                }
            }
            Phase::ClearLatch => {
                if due {
                    // The latch is cleared, so the power-limit trip that
                    // may have set it is cleared with it. Nothing else
                    // ever clears that bit (ADR 0002 decision 7).
                    self.slots[slot as usize].status = self.slots[slot as usize]
                        .status
                        .without(SlotStatus::POWER_LIMIT_TRIPPED);
                    // `finish` first, so the phase is Idle and the line
                    // comes down unless a switch-on blanking still holds
                    // it (ADR 0002 decision 7c).
                    self.finish(dev, slot, ResultCode::Ok);
                    self.release_lclr(dev, slot);
                }
            }
            Phase::CycleOff => {
                if due {
                    self.set_slot_off(dev, slot, false);
                    self.sequences[slot as usize].phase = Phase::WaitLight;
                    self.sequences[slot as usize].deadline_ms =
                        self.now_ms + seq.led_timeout_ms as u64;
                }
            }
            Phase::WaitLight => {
                if lit {
                    self.slots[slot as usize].cross = self.slots[slot as usize]
                        .cross
                        .without(granite_proto::CrossCheck::NO_LED_AFTER_CYCLE);
                    self.finish(dev, slot, ResultCode::Ok);
                } else if due {
                    if seq.press_if_dark && !seq.pressed_once {
                        self.sequences[slot as usize].pressed_once = true;
                        if self.start_press(dev, slot, Button::Pwr, SHORT_PRESS_MS) {
                            self.sequences[slot as usize].phase = Phase::PressOn;
                        } else {
                            self.finish(dev, slot, ResultCode::Failed);
                        }
                    } else {
                        // The rail is on and the host never lit up.
                        self.slots[slot as usize].cross |=
                            granite_proto::CrossCheck::NO_LED_AFTER_CYCLE;
                        self.note(level::WARN, "no led after cycle", Some(slot as u32));
                        self.finish(dev, slot, ResultCode::Failed);
                    }
                }
            }
            Phase::PressOn => {
                if due {
                    self.release_press(dev, slot);
                    self.sequences[slot as usize].phase = Phase::WaitLight;
                    self.sequences[slot as usize].deadline_ms =
                        self.now_ms + seq.led_timeout_ms as u64;
                }
            }
            Phase::PressOff => {
                if due {
                    self.release_press(dev, slot);
                    self.sequences[slot as usize].phase = Phase::WaitDark;
                    self.sequences[slot as usize].deadline_ms =
                        self.now_ms + seq.led_timeout_ms as u64;
                }
            }
            Phase::WaitDark => {
                if !lit {
                    self.finish(dev, slot, ResultCode::Ok);
                } else if due {
                    self.escalate_off(dev, slot);
                }
            }
            Phase::HoldOff => {
                if due {
                    // The button comes out and the LED gets the blink
                    // window to settle: a host that died at second four
                    // of the hold still reads as lit for a while.
                    self.release_press(dev, slot);
                    self.sequences[slot as usize].phase = Phase::ConfirmDark;
                    self.sequences[slot as usize].deadline_ms =
                        self.now_ms + self.led_settle_ms() as u64;
                }
            }
            Phase::ConfirmDark => {
                if !lit {
                    self.finish(dev, slot, ResultCode::Ok);
                } else if due {
                    if matches!(seq.escalate, Escalate::HoldPwrThenCutRail) {
                        // The host took the button for five seconds and
                        // stayed up: cut the rail (ADR 0003 0x51
                        // escalate 3, controller ADR 0004 force_off).
                        self.note(level::WARN, "force off, cutting rail", Some(slot as u32));
                        self.set_slot_off(dev, slot, true);
                        self.sequences[slot as usize].phase = Phase::CutRail;
                        self.sequences[slot as usize].deadline_ms =
                            self.now_ms + CUT_SETTLE_MS as u64;
                    } else {
                        self.finish(dev, slot, ResultCode::Failed);
                    }
                }
            }
            Phase::CutRail => {
                if due {
                    self.finish(dev, slot, ResultCode::Ok);
                }
            }
        }
    }

    /// `node off` ran out of patience (CTRL 0x51).
    fn escalate_off<D: Devices>(&mut self, dev: &mut D, slot: u8) {
        let seq = self.sequences[slot as usize];
        match seq.escalate {
            Escalate::None => self.finish(dev, slot, ResultCode::Failed),
            Escalate::HoldPwr | Escalate::HoldPwrThenCutRail => {
                if self.start_press(dev, slot, Button::Pwr, HOLD_PRESS_MS) {
                    self.sequences[slot as usize].phase = Phase::HoldOff;
                } else {
                    self.finish(dev, slot, ResultCode::Failed);
                }
            }
            Escalate::CutRail => {
                self.set_slot_off(dev, slot, true);
                self.sequences[slot as usize].phase = Phase::CutRail;
                self.sequences[slot as usize].deadline_ms = self.now_ms + CUT_SETTLE_MS as u64;
            }
        }
    }

    /// Release the next slot of a stagger.
    fn step_stagger<D: Devices>(&mut self, dev: &mut D) {
        let Some(stagger) = self.stagger else { return };
        if self.now_ms < stagger.next_ms {
            return;
        }
        let Some(slot) = (0..SLOT_COUNT as u8).find(|s| stagger.remaining & (1 << s) != 0) else {
            self.results.finish(stagger.cmd_seq, ResultCode::Ok);
            self.raise(EventTarget::Plane, EventKind::SequenceDone);
            self.stagger = None;
            return;
        };
        self.set_slot_off(dev, slot, false);
        let next = Stagger {
            remaining: stagger.remaining & !(1 << slot),
            next_ms: self.now_ms + stagger.delay_ms as u64,
            ..stagger
        };
        self.stagger = Some(next);
    }

    /// Answer a `unit_reset` once the unit has had its settling time.
    ///
    /// The command let the hold go; what it reports is what came of it,
    /// which the poll cycle has been filling in ever since: the unit's
    /// hot-swap carries power again, or the fault is still there and the
    /// latch took it back ([`crate::unit_latch`]).
    fn step_unit_releases<D: Devices>(&mut self, dev: &mut D) {
        for unit in 0..UNIT_COUNT {
            let Some(release) = self.unit_releases[unit] else {
                continue;
            };
            if self.now_ms < release.judge_ms {
                continue;
            }
            self.unit_releases[unit] = None;
            let _ = dev;
            let ok = self.unit_present(unit)
                && !self.unit_latch[unit].held()
                && self.units[unit].status.contains(UnitStatus::HOT_SWAP_PGD);
            if !ok {
                self.note(level::WARN, "unit did not come back", Some(unit as u32));
            }
            self.results.finish(
                release.cmd_seq,
                if ok {
                    ResultCode::Ok
                } else {
                    ResultCode::Failed
                },
            );
            self.raise(
                EventTarget::Unit(unit as u8),
                if ok {
                    EventKind::SequenceDone
                } else {
                    EventKind::SequenceFailed
                },
            );
        }
    }

    // --- the commands -------------------------------------------------

    /// Can a command touch this slot at all?
    pub(crate) fn slot_guard(&self, slot: u8) -> Option<ResultCode> {
        let (unit, _) = Self::split(slot);
        if (slot as usize) >= SLOT_COUNT {
            return Some(ResultCode::BadArgument);
        }
        if !self.unit_present(unit) {
            return Some(ResultCode::NotPresent);
        }
        if self.sequences[slot as usize].running() {
            return Some(ResultCode::Conflict);
        }
        None
    }

    /// May this slot's rail be switched on at all?
    ///
    /// ADR 0002 decision 7e, from docs/pm-interface.md: "ID open (or out
    /// of the table) = slot fault, the slot stays off or is latched off."
    /// The answer is [`ResultCode::NotPresent`], which is what the slot
    /// is as far as the plane can tell: there is no module it can
    /// identify in it, whether because the slot is empty, because the
    /// ID contact has left the column, or because the ID has never been
    /// read. The controller turns that into "absent"
    /// (granite-core `JobOutcome::Absent`), and SLOT 0x20's ID_FAULT bit
    /// with the raw count of 0x23 say which of the three it was.
    ///
    /// One bad read is enough: refusing switches nothing off, so there
    /// is nothing to debounce. The debounce is on the *cut*
    /// ([`Plane::step_id_faults`]).
    pub(crate) fn switch_on_guard(&mut self, slot: u8) -> Option<ResultCode> {
        if !self.slot_id[slot as usize].may_switch_on() {
            self.note(level::WARN, "id fault, on refused", Some(slot as u32));
            return Some(ResultCode::NotPresent);
        }
        None
    }

    /// Cut every slot whose module ID has read open, shorted or out of
    /// the table [`crate::id_guard::BAD_READS_TO_CUT`] successful reads
    /// in a row (ADR 0002 decision 7e).
    ///
    /// The cut is the ordinary one, [`Plane::set_slot_off`], so the LCLR
    /// hold of decision 7d goes up with the OFF line and the slot cannot
    /// latch while it is down. A sequence on the slot is ended Failed
    /// first: its node is about to lose its rail, and a press must not be
    /// left held on a node that is going away.
    ///
    /// Nothing repeats: the cut sets the intended state to off, and a
    /// slot that is off is skipped. Only a successful ID read of a table
    /// module clears the verdict again, and the plane never switches the
    /// slot back on by itself - the controller does, once the module is
    /// in.
    fn step_id_faults<D: Devices>(&mut self, dev: &mut D) {
        for slot in 0..SLOT_COUNT as u8 {
            let (unit, _) = Self::split(slot);
            if !self.channels[unit].link.writable() {
                continue;
            }
            if !self.slot_id[slot as usize].cut_due() || self.intended.off(slot) {
                continue;
            }
            self.note(level::ERROR, "id fault, slot off", Some(slot as u32));
            self.raise(EventTarget::Slot(slot), EventKind::SlotIdFault);
            if self.sequences[slot as usize].running() {
                self.finish(dev, slot, ResultCode::Failed);
            }
            self.set_slot_off(dev, slot, true);
        }
    }

    /// CTRL 0x40 enable / disable.
    ///
    /// The write raises no event of its own. `slot_on` and `slot_off`
    /// are what their names say - "a slot's rail came on / went off",
    /// granite-proto event 1 and 2 - and that is a rail edge, which the
    /// poll raises when PGD moves (see `poll_slot`). A command echo
    /// here said it a second time for every cut that worked, and said
    /// it at all for a cut of a slot that was already off; what the
    /// write did is the command's own result in STATUS 0x16, and the
    /// log line below.
    pub(crate) fn cmd_enable<D: Devices>(&mut self, dev: &mut D, slot: u8, on: bool) -> ResultCode {
        if let Some(code) = self.slot_guard(slot) {
            return code;
        }
        if on && let Some(code) = self.switch_on_guard(slot) {
            return code;
        }
        if !self.set_slot_off(dev, slot, !on) {
            return ResultCode::Failed;
        }
        self.note(
            level::INFO,
            if on { "slot on" } else { "slot off" },
            Some(slot as u32),
        );
        ResultCode::Ok
    }

    /// CTRL 0x41 clear the slot's trip latch: a pulse, so it answers
    /// Accepted and ends on the next tick.
    pub(crate) fn cmd_clear_latch<D: Devices>(
        &mut self,
        dev: &mut D,
        slot: u8,
        cmd_seq: u8,
    ) -> ResultCode {
        if let Some(code) = self.slot_guard(slot) {
            return code;
        }
        if !self.start_lclr_pulse(dev, slot, cmd_seq, LCLR_PULSE_MS, false) {
            return ResultCode::Failed;
        }
        ResultCode::Accepted
    }

    /// CTRL 0x44 clear the power min / max.
    pub(crate) fn cmd_clear_min_max(&mut self, slot: u8) -> ResultCode {
        if slot == granite_proto::SLOT_ALL {
            for s in self.slots.iter_mut() {
                s.clear_min_max();
            }
            return ResultCode::Ok;
        }
        if (slot as usize) >= SLOT_COUNT {
            return ResultCode::BadArgument;
        }
        self.slots[slot as usize].clear_min_max();
        ResultCode::Ok
    }

    /// CTRL 0x45 / 0x46 press PWR or RST.
    pub(crate) fn cmd_press<D: Devices>(
        &mut self,
        dev: &mut D,
        slot: u8,
        button: Button,
        ms: u16,
        cmd_seq: u8,
    ) -> ResultCode {
        if !(granite_proto::PRESS_MS_MIN..=granite_proto::PRESS_MS_MAX).contains(&ms) {
            return ResultCode::BadArgument;
        }
        if let Some(code) = self.slot_guard(slot) {
            return code;
        }
        self.begin(slot, cmd_seq, Phase::RawPress, self.now_ms);
        if !self.start_press(dev, slot, button, ms as u32) {
            self.sequences[slot as usize] = Sequence::idle();
            return ResultCode::Failed;
        }
        ResultCode::Accepted
    }

    /// CTRL 0x47 power-cycle.
    pub(crate) fn cmd_power_cycle<D: Devices>(
        &mut self,
        dev: &mut D,
        slot: u8,
        off_delay_s: u16,
        press_if_dark: bool,
        led_timeout_s: u16,
        cmd_seq: u8,
    ) -> ResultCode {
        if let Some(code) = self.slot_guard(slot) {
            return code;
        }
        // The cycle ends with the rail back on, so a slot that may not
        // be switched on is refused before its rail is cut
        // (ADR 0002 decision 7e).
        if let Some(code) = self.switch_on_guard(slot) {
            return code;
        }
        let off_delay_ms = off_delay_s as u32 * 1000;
        if !self.set_slot_off(dev, slot, true) {
            return ResultCode::Failed;
        }
        self.begin(
            slot,
            cmd_seq,
            Phase::CycleOff,
            self.now_ms + off_delay_ms as u64,
        );
        let led_timeout_ms = self.led_timeout_ms(led_timeout_s);
        let seq = &mut self.sequences[slot as usize];
        seq.off_delay_ms = off_delay_ms;
        seq.led_timeout_ms = led_timeout_ms;
        seq.press_if_dark = press_if_dark;
        ResultCode::Accepted
    }

    /// CTRL 0x48 abort.
    pub(crate) fn cmd_abort<D: Devices>(&mut self, dev: &mut D, slot: u8) -> ResultCode {
        if (slot as usize) >= SLOT_COUNT {
            return ResultCode::BadArgument;
        }
        if !self.sequences[slot as usize].running() {
            return ResultCode::Ok;
        }
        self.finish(dev, slot, ResultCode::Failed);
        ResultCode::Ok
    }

    /// CTRL 0x49 module run off / on, with the DISARM ordering of
    /// ADR 0002 decision 6.
    ///
    /// Off: DISARM first, verified on the part, then RUNOFF. On: RUNOFF
    /// released first, then DISARM. A DISARM that does not stick refuses
    /// the command rather than asserting RUNOFF without it.
    pub(crate) fn cmd_module_run<D: Devices>(
        &mut self,
        dev: &mut D,
        slot: u8,
        on: bool,
    ) -> ResultCode {
        if let Some(code) = self.slot_guard(slot) {
            return code;
        }
        let (unit, b) = Self::split(slot);
        let disarm = expander::out_line(b, Out::Disarm);
        let runoff = expander::out_line(b, Out::Runoff);
        if on {
            if !self.drive(dev, slot, runoff, false) {
                return ResultCode::Failed;
            }
            self.intended.set_runoff(slot, false);
            if !self.drive(dev, slot, disarm, false) {
                self.save_intended(dev);
                return ResultCode::Failed;
            }
            self.intended.set_disarm(slot, false);
            self.save_intended(dev);
            ResultCode::Ok
        } else {
            if !self.drive(dev, slot, disarm, true) {
                return ResultCode::Failed;
            }
            if !self.verify_output(dev, unit, disarm, true) {
                // Never RUNOFF without DISARM: the PGOOD-loss trip would
                // fire the moment the module stops.
                self.drive(dev, slot, disarm, false);
                self.note(level::ERROR, "disarm did not hold", Some(slot as u32));
                return ResultCode::Refused;
            }
            self.intended.set_disarm(slot, true);
            if !self.drive(dev, slot, runoff, true) {
                self.save_intended(dev);
                return ResultCode::Failed;
            }
            self.intended.set_runoff(slot, true);
            self.save_intended(dev);
            ResultCode::Ok
        }
    }

    /// CTRL 0x4A unit hot-swap reset: let the firmware hold go.
    ///
    /// With the LM5069-2 there is nothing to re-arm in hardware - the
    /// part has been retrying all along - so this releases U_OFF, starts
    /// the fault window from scratch and answers
    /// [`UNIT_RELEASE_MS`] later with what the unit did (ADR 0005
    /// decision 3). On a unit that is not held it is the same release
    /// and costs the unit nothing: it is already on.
    pub(crate) fn cmd_unit_reset<D: Devices>(
        &mut self,
        dev: &mut D,
        unit: u8,
        cmd_seq: u8,
    ) -> ResultCode {
        let u = unit as usize;
        if u >= UNIT_COUNT {
            return ResultCode::BadArgument;
        }
        if !self.unit_present(u) {
            return ResultCode::NotPresent;
        }
        if self.unit_releases[u].is_some() {
            return ResultCode::Conflict;
        }
        let was_held = self.unit_latch[u].held();
        self.unit_latch[u].release();
        self.intended.set_u_off(unit, false);
        self.save_intended(dev);
        if !self.drive_unit_line(dev, u, expander::LINE_U_OFF, false) {
            // The line never moved: take the hold back rather than
            // claim a unit is on when its U_OFF is still out.
            if was_held {
                self.unit_latch[u].hold();
                self.intended.set_u_off(unit, true);
                self.save_intended(dev);
            }
            return ResultCode::Failed;
        }
        self.units[u].status = self
            .units[u]
            .status
            .without(UnitStatus::U_OFF_ASSERTED | UnitStatus::HOT_SWAP_LATCHED_OFF);
        self.unit_releases[u] = Some(UnitRelease {
            judge_ms: self.now_ms + UNIT_RELEASE_MS as u64,
            cmd_seq,
        });
        self.note(level::INFO, "unit reset", Some(unit as u32));
        ResultCode::Accepted
    }

    /// CTRL 0x4B stagger on.
    ///
    /// Every named slot goes off first and comes back one at a time
    /// (ADR 0002 decision 6), so naming a slot that already carries a
    /// board cuts it. That is this command's contract and it stays
    /// here: which slots may be cut is the caller's decision. The
    /// controller's `on_all` names only the slots whose rail is down
    /// (controller ADR 0004 decision 4, `NodeCommand::OnAll` of
    /// granite-core).
    pub(crate) fn cmd_stagger<D: Devices>(
        &mut self,
        dev: &mut D,
        slots: granite_proto::IndexBitmap,
        delay_ms: u16,
        cmd_seq: u8,
    ) -> ResultCode {
        if self.stagger.is_some() {
            return ResultCode::Busy;
        }
        let mut remaining = 0u8;
        for slot in 0..SLOT_COUNT as u8 {
            if !slots.has(slot) {
                continue;
            }
            let (unit, _) = Self::split(slot);
            if !self.unit_present(unit) || self.sequences[slot as usize].running() {
                continue;
            }
            // A slot that may not be switched on is left out rather than
            // cut and left down (ADR 0002 decision 7e).
            if self.switch_on_guard(slot).is_some() {
                continue;
            }
            // Everything named goes off first, then comes back one at a
            // time (ADR 0002 decision 6).
            self.set_slot_off(dev, slot, true);
            remaining |= 1 << slot;
        }
        if remaining == 0 {
            return ResultCode::NotPresent;
        }
        self.stagger = Some(Stagger {
            remaining,
            delay_ms,
            next_ms: self.now_ms + delay_ms as u64,
            cmd_seq,
        });
        ResultCode::Accepted
    }

    /// CTRL 0x4C reboot: the intended state goes to the backup registers
    /// marked as a commanded reset, and the firmware does the rest.
    pub(crate) fn cmd_reboot<D: Devices>(&mut self, dev: &mut D) -> ResultCode {
        self.backup.set_commanded_reboot(true);
        self.save_intended(dev);
        self.note(level::INFO, "reboot requested", None);
        self.reset_request = true;
        ResultCode::Ok
    }

    /// CTRL 0x4D reset the unit expanders: EXP_RSTN is bused, so every
    /// slot goes ON for the pulse before the plane re-applies its state.
    pub(crate) fn cmd_reset_expanders<D: Devices>(&mut self, dev: &mut D) -> ResultCode {
        self.note(level::WARN, "expander reset", None);
        // Any press is released first: the expander is about to forget
        // its outputs and the photoMOS would be left to PRESS_EN alone.
        for slot in 0..SLOT_COUNT as u8 {
            if self.sequences[slot as usize].running() {
                self.finish(dev, slot, ResultCode::Failed);
            }
        }
        dev.pins().pulse_expander_reset();
        for unit in 0..UNIT_COUNT {
            if !self.unit_present(unit) {
                continue;
            }
            self.expanders[unit].release_all();
            self.units[unit].status |= UnitStatus::RESET_SEEN;
            self.raise(EventTarget::Unit(unit as u8), EventKind::UnitResetSeen);
            self.link_event(unit, LinkEvent::ConfigLost);
            self.configure_unit(dev, unit);
        }
        ResultCode::Ok
    }

    /// CTRL 0x50 node on: the rail on if it is off, then a PWR press if
    /// the host stays dark.
    pub(crate) fn cmd_node_on<D: Devices>(
        &mut self,
        dev: &mut D,
        slot: u8,
        led_timeout_s: u16,
        cmd_seq: u8,
    ) -> ResultCode {
        if let Some(code) = self.slot_guard(slot) {
            return code;
        }
        if let Some(code) = self.switch_on_guard(slot) {
            return code;
        }
        if self.slots[slot as usize].led.mode == LedMode::On {
            // Already up: nothing to do, as the controller's `on` verb
            // asks (controller ADR 0004).
            return ResultCode::Ok;
        }
        if self.intended.off(slot) && !self.set_slot_off(dev, slot, false) {
            return ResultCode::Failed;
        }
        let led_timeout_ms = self.led_timeout_ms(led_timeout_s);
        self.begin(
            slot,
            cmd_seq,
            Phase::WaitLight,
            self.now_ms + led_timeout_ms as u64,
        );
        let seq = &mut self.sequences[slot as usize];
        seq.led_timeout_ms = led_timeout_ms;
        seq.press_if_dark = true;
        ResultCode::Accepted
    }

    /// CTRL 0x51 node off: a short press, then the escalation ladder. A
    /// timeout of 0 skips the short press and escalates at once, which
    /// is the controller's `force_off`.
    pub(crate) fn cmd_node_off<D: Devices>(
        &mut self,
        dev: &mut D,
        slot: u8,
        timeout_s: u16,
        escalate: Escalate,
        cmd_seq: u8,
    ) -> ResultCode {
        if let Some(code) = self.slot_guard(slot) {
            return code;
        }
        if !self.slots[slot as usize].led.shows_light() && timeout_s != 0 {
            // Already dark.
            return ResultCode::Ok;
        }
        self.begin(slot, cmd_seq, Phase::PressOff, self.now_ms);
        let led_timeout_ms = self.led_timeout_ms(timeout_s);
        let seq = &mut self.sequences[slot as usize];
        seq.escalate = escalate;
        seq.led_timeout_ms = led_timeout_ms;
        if timeout_s == 0 {
            self.sequences[slot as usize].phase = Phase::WaitDark;
            self.sequences[slot as usize].deadline_ms = self.now_ms;
            self.escalate_off(dev, slot);
            if !self.sequences[slot as usize].running() {
                // The escalation finished inside this call (it failed to
                // start): its result is already recorded.
                return self
                    .results
                    .get(cmd_seq)
                    .map_or(ResultCode::Failed, |h| h.code);
            }
            return ResultCode::Accepted;
        }
        if !self.start_press(dev, slot, Button::Pwr, SHORT_PRESS_MS) {
            self.sequences[slot as usize] = Sequence::idle();
            return ResultCode::Failed;
        }
        ResultCode::Accepted
    }
}
