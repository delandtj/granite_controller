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
use crate::model::POLL_PERIOD_MS;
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

/// How much longer it waits for a rail that has not gone down by then
/// before it calls the cut failed.
pub const CUT_GIVE_UP_MS: u32 = 2_000;

/// How long a power-cycle keeps trying to switch its rail back on when
/// the expander does not take the write. Longer than the re-scan
/// ([`crate::discovery::RESCAN_MS`]), so a unit that dropped off the
/// chain for a moment does not leave its node off.
pub const RAIL_ON_GIVE_UP_MS: u32 = 3_000;

/// Which button a press holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    /// PWRD, the front panel's power contact.
    Pwr,
    /// RSTD, the reset contact.
    Rst,
}

impl Button {
    /// The expander output of this button.
    pub(crate) const fn out(self) -> Out {
        match self {
            Button::Pwr => Out::Pwrd,
            Button::Rst => Out::Rstd,
        }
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
    /// Rail off, waiting for its turn in the plane's stagger (CTRL 0x4B).
    /// [`Stagger`] owns the timing; the phase is what makes the slot
    /// busy for every other command.
    WaitStagger,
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
    /// The power-up clear of [`crate::power_up_clear`] sets this, and so
    /// does a slot that waits in a stagger, whose outcome is the plane's. A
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

    /// True while the slot waits its turn in a stagger.
    pub const fn waits_in_stagger(&self) -> bool {
        matches!(self.phase, Phase::WaitStagger)
    }

    /// What SLOT 0x2D reports.
    pub const fn state(&self) -> SequenceState {
        match self.phase {
            Phase::Idle => self.last,
            Phase::RawPress | Phase::PressOn | Phase::PressOff | Phase::HoldOff => {
                SequenceState::Pressing
            }
            Phase::CycleOff
            | Phase::WaitDark
            | Phase::ConfirmDark
            | Phase::CutRail
            | Phase::WaitStagger => {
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
    /// A slot could not be switched on, so the command ends failed.
    pub failed: bool,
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

    /// Read the expander's output registers back and check that `line`
    /// holds `on`. The caller has the unit's channel selected (every
    /// caller comes through [`Plane::apply_outputs`] first).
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

    /// Switch a slot's rail off or on: in the intended state, on the
    /// expander and in the backup registers. False is a write the part
    /// has not taken, or a switch-on that was refused.
    ///
    /// Every switch-on the plane does comes through here - `enable`,
    /// `node on`, the power-cycle's rail-on step, the stagger - so this
    /// is also where the switch-on blanking of
    /// [`crate::switch_on_blank`] opens its window (ADR 0002 decision
    /// 7c). Every *cut* comes through here too. That LCLR is up before
    /// OFF moves, either way, is [`crate::outputs::next_latch`]'s work.
    ///
    /// The two directions fail differently on purpose:
    ///
    /// - A **cut** the part did not take stays intended, and
    ///   [`Plane::reconcile_outputs`] writes it on every tick until it
    ///   is taken.
    /// - A **switch-on** the part did not take has not happened: the
    ///   slot goes back to what it was, and only a new call switches it
    ///   on. A rail that comes up seconds after its command said
    ///   "failed" is one nobody is expecting.
    pub(crate) fn set_slot_off<D: Devices>(&mut self, dev: &mut D, slot: u8, off: bool) -> bool {
        let (unit, b) = Self::split(slot);
        let line = expander::out_line(b, Out::Off);
        if off {
            self.intended.set_off(slot, true);
            self.save_intended(dev);
            // A cut is written even when the part should be holding it
            // already: a second `off` is what an operator tries when
            // the first one does not seem to have worked.
            let held = self.expanders[unit].get_output(line);
            self.expanders[unit].doubt();
            self.apply_outputs(dev, unit);
            // A line that moved was taken, whatever became of a write
            // after it; one that was up already needs this one.
            return self.line_is(unit, line, true)
                && (!held || !self.expanders[unit].in_doubt());
        }

        if !self.slot_id[slot as usize].may_switch_on() {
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
        let was_off = self.intended.off(slot);
        let blank = self.switch_on_blank[slot as usize];
        // The window is for a rail that is about to come up, and not
        // for a slot whose latch is set: that one stays latched, and is
        // cleared by `clear_latch`, by the power-up clear or by a cut
        // (ADR 0002 decision 7). It is not a sequence and claims no
        // [`Phase`], so whatever the switch-on is part of runs on.
        if self.expanders[unit].get_output(line)
            && !self.slots[slot as usize]
                .status
                .contains(SlotStatus::TRIPPED)
        {
            self.switch_on_blank[slot as usize].start(self.now_ms);
        }
        self.intended.set_off(slot, false);
        self.apply_outputs(dev, unit);
        if !self.line_is(unit, line, false) {
            self.intended.set_off(slot, was_off);
            self.switch_on_blank[slot as usize] = blank;
            return false;
        }
        let model = &mut self.slots[slot as usize];
        model.retry = model.retry.switched_on();
        self.save_intended(dev);
        true
    }

    /// Whether a slot that was cut really carries nothing: the part took
    /// the OFF line, and a fresh sample reads the rail down.
    fn rail_is_off(&self, slot: u8) -> bool {
        let (unit, b) = Self::split(slot);
        let model = &self.slots[slot as usize];
        self.line_is(unit, expander::out_line(b, Out::Off), true)
            && !self.expanders[unit].in_doubt()
            && model.sampled_since(self.now_ms.saturating_sub(2 * POLL_PERIOD_MS as u64))
            && !model.status.contains(SlotStatus::PGD)
    }

    /// Start a press on a slot, toggling PC6 at once so PRESS_EN is up
    /// before the photoMOS LED has current. False is a press the part
    /// did not take, which then does not happen.
    pub(crate) fn start_press<D: Devices>(
        &mut self,
        dev: &mut D,
        slot: u8,
        button: Button,
        ms: u32,
    ) -> bool {
        let (unit, b) = Self::split(slot);
        self.sequences[slot as usize].press = Some(button);
        self.apply_outputs(dev, unit);
        if !self.line_is(unit, expander::out_line(b, button.out()), true) {
            self.release_press(slot);
            return false;
        }
        dev.pins().toggle_press_trigger();
        self.press_trig_ms = self.now_ms;
        self.sequences[slot as usize].deadline_ms = self.now_ms + ms as u64;
        true
    }

    /// Release whatever button a slot holds. The line follows at the
    /// end of the tick ([`Plane::reconcile_outputs`]).
    pub(crate) fn release_press(&mut self, slot: u8) {
        self.sequences[slot as usize].press = None;
    }

    /// End the sequences on a unit that went away.
    ///
    /// What they were waiting for was a sample: a unit that comes back
    /// starts with its LEDs unknown, and "dark" then says nothing about
    /// the host. Two do not depend on one and run on: a power-cycle in
    /// its off phase has only a time to wait for, and a cut looks at the
    /// rail itself ([`Phase::CutRail`]).
    pub(crate) fn fail_watchers(&mut self, unit: usize) {
        for slot in [2 * unit, 2 * unit + 1] {
            if !matches!(
                self.sequences[slot].phase,
                Phase::Idle | Phase::CycleOff | Phase::CutRail | Phase::WaitStagger
            ) {
                self.finish(slot as u8, ResultCode::Failed);
            }
        }
    }

    /// End a slot's sequence with a result.
    ///
    /// A `quiet` sequence (the power-up clear) belongs to no command, so
    /// it leaves the result memory, the event ring and the reported
    /// sequence state exactly as the last real command left them.
    pub(crate) fn finish(&mut self, slot: u8, code: ResultCode) {
        if !self.sequences[slot as usize].running() {
            return;
        }
        self.release_press(slot);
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
        let (unit, b) = Self::split(slot);
        let before = self.sequences[slot as usize];
        self.begin(slot, cmd_seq, Phase::ClearLatch, self.now_ms + hold_ms as u64);
        self.sequences[slot as usize].quiet = quiet;
        self.apply_outputs(dev, unit);
        if !self.line_is(unit, expander::out_line(b, Out::Lclr), true) {
            self.sequences[slot as usize] = before;
            return false;
        }
        true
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

    /// Have a slot wait its turn in the stagger. It ends without a
    /// result of its own and reports what it reported before.
    fn wait_in_stagger(&mut self, slot: u8, cmd_seq: u8) {
        let last = self.sequences[slot as usize].last;
        self.begin(slot, cmd_seq, Phase::WaitStagger, 0);
        let seq = &mut self.sequences[slot as usize];
        seq.quiet = true;
        seq.last = last;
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
        self.step_switch_on_blanks();
        self.step_id_faults(dev);
        self.reconcile_outputs(dev);
    }

    /// End the switch-on blanking windows whose time is up
    /// ([`crate::switch_on_blank`], ADR 0002 decision 7c).
    ///
    /// The latch is read from this cycle's poll, so a window that ends
    /// with it set means a real overvoltage, or an OV_KILL pulse wider
    /// than [`crate::switch_on_blank::SWITCH_ON_BLANK_MS`]. Either way
    /// the slot stays latched and is reported exactly as before; the log
    /// line is the only trace the blanking leaves.
    fn step_switch_on_blanks(&mut self) {
        for slot in 0..SLOT_COUNT as u8 {
            if !self.switch_on_blank[slot as usize].over(self.now_ms) {
                continue;
            }
            self.switch_on_blank[slot as usize].end();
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
            // Nothing to do, or `step_stagger` does it.
            Phase::Idle | Phase::WaitStagger => {}
            Phase::RawPress => {
                if due {
                    self.finish(slot, ResultCode::Ok);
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
                    // The line comes down with the phase, unless a
                    // switch-on blanking still holds it (ADR 0002
                    // decision 7c).
                    self.finish(slot, ResultCode::Ok);
                }
            }
            Phase::CycleOff => {
                if due {
                    let writable = self.channels[Self::split(slot).0].link.writable();
                    if writable && self.set_slot_off(dev, slot, false) {
                        self.sequences[slot as usize].phase = Phase::WaitLight;
                        self.sequences[slot as usize].deadline_ms =
                            self.now_ms + seq.led_timeout_ms as u64;
                    } else if (writable && !self.slot_id[slot as usize].may_switch_on())
                        || self.now_ms >= seq.deadline_ms + RAIL_ON_GIVE_UP_MS as u64
                    {
                        self.note(level::ERROR, "cycle left slot off", Some(slot as u32));
                        self.finish(slot, ResultCode::Failed);
                    }
                }
            }
            Phase::WaitLight => {
                if lit {
                    self.slots[slot as usize].cross = self.slots[slot as usize]
                        .cross
                        .without(granite_proto::CrossCheck::NO_LED_AFTER_CYCLE);
                    self.finish(slot, ResultCode::Ok);
                } else if due {
                    if seq.press_if_dark && !seq.pressed_once {
                        self.sequences[slot as usize].pressed_once = true;
                        if self.start_press(dev, slot, Button::Pwr, SHORT_PRESS_MS) {
                            self.sequences[slot as usize].phase = Phase::PressOn;
                        } else {
                            self.finish(slot, ResultCode::Failed);
                        }
                    } else {
                        // The rail is on and the host never lit up.
                        self.slots[slot as usize].cross |=
                            granite_proto::CrossCheck::NO_LED_AFTER_CYCLE;
                        self.note(level::WARN, "no led after cycle", Some(slot as u32));
                        self.finish(slot, ResultCode::Failed);
                    }
                }
            }
            Phase::PressOn => {
                if due {
                    self.release_press(slot);
                    self.sequences[slot as usize].phase = Phase::WaitLight;
                    self.sequences[slot as usize].deadline_ms =
                        self.now_ms + seq.led_timeout_ms as u64;
                }
            }
            Phase::PressOff => {
                if due {
                    self.release_press(slot);
                    self.sequences[slot as usize].phase = Phase::WaitDark;
                    self.sequences[slot as usize].deadline_ms =
                        self.now_ms + seq.led_timeout_ms as u64;
                }
            }
            Phase::WaitDark => {
                if !lit {
                    self.finish(slot, ResultCode::Ok);
                } else if due {
                    self.escalate_off(dev, slot);
                }
            }
            Phase::HoldOff => {
                if due {
                    // The button comes out and the LED gets the blink
                    // window to settle: a host that died at second four
                    // of the hold still reads as lit for a while.
                    self.release_press(slot);
                    self.sequences[slot as usize].phase = Phase::ConfirmDark;
                    self.sequences[slot as usize].deadline_ms =
                        self.now_ms + self.led_settle_ms() as u64;
                }
            }
            Phase::ConfirmDark => {
                if !lit {
                    self.finish(slot, ResultCode::Ok);
                } else if due {
                    if matches!(seq.escalate, Escalate::HoldPwrThenCutRail) {
                        // The host took the button for five seconds and
                        // stayed up: cut the rail (ADR 0003 0x51
                        // escalate 3, controller ADR 0004 force_off).
                        self.note(level::WARN, "force off, cutting rail", Some(slot as u32));
                        self.cut_rail(dev, slot);
                    } else {
                        self.finish(slot, ResultCode::Failed);
                    }
                }
            }
            Phase::CutRail => {
                if due && self.rail_is_off(slot) {
                    self.finish(slot, ResultCode::Ok);
                } else if self.now_ms >= seq.deadline_ms + CUT_GIVE_UP_MS as u64 {
                    // The slot stays intended off, so the line is still
                    // written if that is what is missing.
                    self.note(level::ERROR, "cut, rail not down", Some(slot as u32));
                    self.finish(slot, ResultCode::Failed);
                }
            }
        }
    }

    /// Cut a slot's rail as the last step of a sequence. Whether that
    /// worked is for [`Phase::CutRail`] to find out.
    fn cut_rail<D: Devices>(&mut self, dev: &mut D, slot: u8) {
        self.set_slot_off(dev, slot, true);
        self.sequences[slot as usize].phase = Phase::CutRail;
        self.sequences[slot as usize].deadline_ms = self.now_ms + CUT_SETTLE_MS as u64;
    }

    /// `node off` ran out of patience (CTRL 0x51).
    fn escalate_off<D: Devices>(&mut self, dev: &mut D, slot: u8) {
        let seq = self.sequences[slot as usize];
        match seq.escalate {
            Escalate::None => self.finish(slot, ResultCode::Failed),
            Escalate::HoldPwr | Escalate::HoldPwrThenCutRail => {
                if self.start_press(dev, slot, Button::Pwr, HOLD_PRESS_MS) {
                    self.sequences[slot as usize].phase = Phase::HoldOff;
                } else {
                    self.finish(slot, ResultCode::Failed);
                }
            }
            Escalate::CutRail => self.cut_rail(dev, slot),
        }
    }

    /// Slots that wait their turn in the stagger.
    fn first_waiting(&self) -> Option<u8> {
        (0..SLOT_COUNT as u8).find(|s| self.sequences[*s as usize].waits_in_stagger())
    }

    /// Release the next slot of a stagger.
    ///
    /// A release the part does not take, or whose unit is away for a
    /// moment, is tried again on the next tick, for as long as a
    /// power-cycle tries its own ([`RAIL_ON_GIVE_UP_MS`]). After that
    /// the slot is left off, the others still get their turn and the
    /// command ends failed.
    fn step_stagger<D: Devices>(&mut self, dev: &mut D) {
        let Some(mut stagger) = self.stagger else {
            return;
        };
        if self.now_ms < stagger.next_ms {
            return;
        }
        let Some(slot) = self.first_waiting() else {
            self.stagger = None;
            let (code, kind) = if stagger.failed {
                (ResultCode::Failed, EventKind::SequenceFailed)
            } else {
                (ResultCode::Ok, EventKind::SequenceDone)
            };
            self.results.finish(stagger.cmd_seq, code);
            self.raise(EventTarget::Plane, kind);
            return;
        };
        let writable = self.channels[Self::split(slot).0].link.writable();
        if writable && self.set_slot_off(dev, slot, false) {
            self.finish(slot, ResultCode::Ok);
        } else if (writable && !self.slot_id[slot as usize].may_switch_on())
            || self.now_ms >= stagger.next_ms + RAIL_ON_GIVE_UP_MS as u64
        {
            self.note(level::ERROR, "stagger left slot off", Some(slot as u32));
            self.finish(slot, ResultCode::Failed);
            stagger.failed = true;
        } else {
            return;
        }
        stagger.next_ms = self.now_ms + stagger.delay_ms as u64;
        self.stagger = Some(stagger);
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
                self.finish(slot, ResultCode::Failed);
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
        let was_off = self.intended.off(slot);
        if !self.set_slot_off(dev, slot, true) {
            // A cycle that fails before it began leaves the slot as it
            // was. Without this the cut would still land later, with
            // nothing left to bring the rail back.
            self.intended.set_off(slot, was_off);
            self.save_intended(dev);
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

    /// CTRL 0x48 abort. A slot that waits in a stagger leaves it and stays
    /// off; the stagger goes on without it.
    pub(crate) fn cmd_abort(&mut self, slot: u8) -> ResultCode {
        if (slot as usize) >= SLOT_COUNT {
            return ResultCode::BadArgument;
        }
        if !self.sequences[slot as usize].running() {
            return ResultCode::Ok;
        }
        self.finish(slot, ResultCode::Failed);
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
        // One line at a time, each accepted by the part before the next
        // one is asked for; a line that is not is taken back.
        let before = self.intended;
        if on {
            self.intended.set_runoff(slot, false);
            self.apply_outputs(dev, unit);
            if !self.line_is(unit, runoff, false) {
                self.intended = before;
                return ResultCode::Failed;
            }
            let halfway = self.intended;
            self.intended.set_disarm(slot, false);
            self.apply_outputs(dev, unit);
            let ok = self.line_is(unit, disarm, false);
            if !ok {
                self.intended = halfway;
            }
            self.save_intended(dev);
            if ok { ResultCode::Ok } else { ResultCode::Failed }
        } else {
            self.intended.set_disarm(slot, true);
            self.apply_outputs(dev, unit);
            if !self.line_is(unit, disarm, true) {
                self.intended = before;
                return ResultCode::Failed;
            }
            if !self.verify_output(dev, unit, disarm, true) {
                // Never RUNOFF without DISARM: the PGOOD-loss trip would
                // fire the moment the module stops.
                self.intended = before;
                self.note(level::ERROR, "disarm did not hold", Some(slot as u32));
                return ResultCode::Refused;
            }
            let halfway = self.intended;
            self.intended.set_runoff(slot, true);
            self.apply_outputs(dev, unit);
            let ok = self.line_is(unit, runoff, true);
            if !ok {
                self.intended = halfway;
            }
            self.save_intended(dev);
            if ok { ResultCode::Ok } else { ResultCode::Failed }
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
        self.apply_outputs(dev, u);
        if !self.line_is(u, expander::LINE_U_OFF, false) {
            // The line never moved: take the hold back rather than
            // claim a unit is on when its U_OFF is still out.
            if was_held {
                self.unit_latch[u].hold();
                self.intended.set_u_off(unit, true);
            }
            return ResultCode::Failed;
        }
        self.save_intended(dev);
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
        let mut any = false;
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
            self.wait_in_stagger(slot, cmd_seq);
            any = true;
        }
        if !any {
            return ResultCode::NotPresent;
        }
        self.stagger = Some(Stagger {
            failed: false,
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
            let seq = &self.sequences[slot as usize];
            if seq.running() && !seq.waits_in_stagger() {
                self.finish(slot, ResultCode::Failed);
            }
        }
        dev.pins().pulse_expander_reset();
        for unit in 0..UNIT_COUNT {
            if !self.unit_present(unit) {
                continue;
            }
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
