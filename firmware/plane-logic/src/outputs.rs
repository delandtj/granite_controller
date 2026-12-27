//! The output lines of a unit: what they should be, and getting the part
//! to agree (firmware/docs/state-machine-audit.md P2).
//!
//! Nothing in the plane sets a line. A command, a sequence or a fault
//! changes the *state* - the intended state, a sequence's phase or press,
//! a blanking window - and [`Plane::wanted_latch`] says what the lines
//! are for that state. [`Plane::apply_outputs`] then writes whatever the
//! expander has not accepted yet: once from the place that changed the
//! state, because a command wants to know whether it worked, and once
//! per unit at the end of every tick, which is what gets a line there
//! whose write was refused.
//!
//! ```text
//! intended, sequences, blanking --wanted_latch--> wanted
//!                                                   | next_latch
//! accepted by the part <------- write --------------+
//! ```
//!
//! Two rules:
//!
//! - **The order of the writes** is [`next_latch`]'s: LCLR is up before
//!   an OFF line moves either way, and it does not come down in the same
//!   write (ADR 0002 decisions 7c and 7d).
//! - **Nothing here switches a slot on.** The wanted OFF line is the
//!   intended state's, and [`Plane::set_slot_off`] takes a switch-on the
//!   part refused back out of the intended state. A rail comes on inside
//!   the command or the sequence that asked for it, or not at all.

use granite_proto::UNIT_COUNT;

use crate::device::{DeviceError, Devices};
use crate::drivers::expander::{self, Latch, Line, Out};
use crate::plane::Plane;
use crate::sequencer::Phase;

/// The next latch to write on the way from `held` to `wanted`.
///
/// At most three steps, and usually one: raise LCLR where it is wanted
/// if an OFF line is about to move; move everything but an LCLR that has
/// to come down after its OFF line; then that one.
pub fn next_latch(held: Latch, wanted: Latch) -> Latch {
    let lclr = |b| expander::out_line(b, Out::Lclr);
    let off_moves = [false, true].map(|b| {
        let line = expander::out_line(b, Out::Off);
        held.get(line) != wanted.get(line)
    });
    let mut first = held;
    let mut next = wanted;
    for (half, moves) in off_moves.into_iter().enumerate() {
        let line = lclr(half == 1);
        if moves && wanted.get(line) {
            first.set(line, true);
        }
        if moves && held.get(line) {
            next.set(line, true);
        }
    }
    if first != held { first } else { next }
}

impl Plane {
    /// The output latch the plane's state asks for on unit `unit`: every
    /// line, from the state alone.
    pub fn wanted_latch(&self, unit: usize) -> Latch {
        let mut latch = Latch::RELEASED;
        for half in 0..2usize {
            let index = 2 * unit + half;
            let slot = index as u8;
            let mut set = |line, on| latch.set(expander::out_line(half == 1, line), on);
            set(Out::Off, self.intended.off(slot));
            set(Out::Lclr, self.lclr_wanted(slot));
            set(Out::Runoff, self.intended.runoff(slot));
            set(Out::Disarm, self.intended.disarm(slot));
            if let Some(button) = self.sequences[index].press {
                set(button.out(), true);
            }
        }
        latch.set(expander::LINE_U_OFF, self.intended.u_off(unit as u8));
        latch
    }

    /// True while any holder wants a slot's LCLR line up.
    ///
    /// Three of them share the one line: the clear pulse of
    /// [`Phase::ClearLatch`] (the commanded clear of CTRL 0x41 and the
    /// power-up clear of [`crate::power_up_clear`]), the switch-on
    /// blanking of [`crate::switch_on_blank`] (decision 7c) and the hold
    /// while the slot is off (decision 7d). The line comes down only
    /// when none of them wants it, so the effective hold is the longest
    /// and no holder ever cuts another short.
    pub(crate) fn lclr_wanted(&self, slot: u8) -> bool {
        self.switch_on_blank[slot as usize].active()
            || matches!(self.sequences[slot as usize].phase, Phase::ClearLatch)
            || self.intended.off(slot)
    }

    /// Bring a unit's output lines to what the state asks for, as far as
    /// the part takes it. Writes nothing when they are there already.
    ///
    /// One refused write is tried again at once; after a second the rest
    /// waits for the next tick. Neither counts toward losing the unit:
    /// the poll reads the same part twenty times a second and is the one
    /// to say that it is gone, and a line retried on every tick would
    /// otherwise lose a unit over one short disturbance.
    pub(crate) fn apply_outputs<D: Devices>(&mut self, dev: &mut D, unit: usize) {
        let wanted = self.wanted_latch(unit);
        let mut refused = false;
        while self.channels[unit].link.writable() && !self.expanders[unit].holds(wanted) {
            let held = self.expanders[unit].latch();
            let next = next_latch(held, wanted);
            let written = self
                .mux
                .select(dev.bus(), unit as u8)
                .and_then(|()| self.expanders[unit].write(dev.bus(), next));
            match written {
                Ok(()) => self.note_rail_switched(unit, held, next),
                Err(DeviceError::Stuck) => {
                    self.segment_error(dev, unit, DeviceError::Stuck);
                    return;
                }
                Err(e) => {
                    self.count_segment_error(unit, e);
                    if e != DeviceError::Nak {
                        self.mux.invalidate();
                    }
                    if refused {
                        return;
                    }
                    refused = true;
                }
            }
        }
    }

    /// The same for every unit, at the end of every tick.
    pub(crate) fn reconcile_outputs<D: Devices>(&mut self, dev: &mut D) {
        for unit in 0..UNIT_COUNT {
            self.apply_outputs(dev, unit);
        }
    }

    /// Whether the part has accepted `line` at `on`, on a unit that
    /// holds its configuration.
    pub(crate) fn line_is(&self, unit: usize, line: Line, on: bool) -> bool {
        self.channels[unit].link.writable() && self.expanders[unit].get_output(line) == on
    }

    /// A write that moved an OFF line has changed a rail, so the LED
    /// tracking of that slot starts over rather than carrying a blink
    /// across the switch.
    fn note_rail_switched(&mut self, unit: usize, from: Latch, to: Latch) {
        for half in 0..2usize {
            let line = expander::out_line(half == 1, Out::Off);
            let off = to.get(line);
            if from.get(line) != off {
                let led = &mut self.slots[2 * unit + half].led;
                led.restart(self.now_ms, led.lit && !off);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A_OFF: Line = expander::out_line(false, Out::Off);
    const A_LCLR: Line = expander::out_line(false, Out::Lclr);
    const B_OFF: Line = expander::out_line(true, Out::Off);
    const B_LCLR: Line = expander::out_line(true, Out::Lclr);
    const A_PWRD: Line = expander::out_line(false, Out::Pwrd);

    fn latch(lines: &[Line]) -> Latch {
        let mut l = Latch::RELEASED;
        for line in lines {
            l.set(*line, true);
        }
        l
    }

    /// Every write between two latches.
    fn steps(mut held: Latch, wanted: Latch) -> std::vec::Vec<Latch> {
        let mut all = std::vec::Vec::new();
        while held != wanted {
            held = next_latch(held, wanted);
            all.push(held);
            assert!(all.len() <= 3, "it gets there");
        }
        all
    }

    #[test]
    fn a_cut_raises_lclr_first() {
        assert_eq!(
            steps(latch(&[]), latch(&[A_OFF, A_LCLR])),
            [latch(&[A_LCLR]), latch(&[A_OFF, A_LCLR])]
        );
        assert_eq!(
            steps(latch(&[A_PWRD]), latch(&[B_OFF, B_LCLR])),
            [latch(&[A_PWRD, B_LCLR]), latch(&[B_OFF, B_LCLR])]
        );
    }

    #[test]
    fn a_blanked_switch_on_moves_off_alone() {
        assert_eq!(
            steps(latch(&[A_OFF, A_LCLR]), latch(&[A_LCLR])),
            [latch(&[A_LCLR])]
        );
    }

    #[test]
    fn lclr_never_comes_down_with_the_off_line() {
        assert_eq!(
            steps(latch(&[A_OFF, A_LCLR]), latch(&[])),
            [latch(&[A_LCLR]), latch(&[])]
        );
    }

    #[test]
    fn everything_else_is_one_write() {
        assert_eq!(steps(latch(&[]), latch(&[A_PWRD])), [latch(&[A_PWRD])]);
        assert_eq!(steps(latch(&[A_LCLR]), latch(&[])), [latch(&[])]);
    }

    #[test]
    fn no_step_between_any_two_states_breaks_the_order() {
        let lines = [A_OFF, A_LCLR, B_OFF, B_LCLR];
        let of = |bits: usize| {
            let mut l = Latch::RELEASED;
            for (i, line) in lines.iter().enumerate() {
                l.set(*line, bits & (1 << i) != 0);
            }
            l
        };
        for from in 0..16 {
            for to in 0..16 {
                let mut held = of(from);
                for next in steps(held, of(to)) {
                    for (off, lclr) in [(A_OFF, A_LCLR), (B_OFF, B_LCLR)] {
                        if held.get(off) != next.get(off) {
                            assert_eq!(held.get(lclr), next.get(lclr), "{from} {to}");
                        }
                    }
                    held = next;
                }
            }
        }
    }
}
