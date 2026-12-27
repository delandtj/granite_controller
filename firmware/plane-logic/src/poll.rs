//! The poll schedule of ADR 0002 decision 5.
//!
//! One cycle every 50 ms (20 Hz) over every present unit: the expander's
//! three input ports, then each slot's monitor bus voltage, current,
//! power and die temperature, and DIAG_ALRT whenever the slot's ALERT
//! node changed. The unit's own monitor goes at 2 Hz, the ID ADCs at
//! 1 Hz - or at once on a PG or presence change - and each unit
//! expander's configuration registers at 1 Hz as well, which is what
//! catches one that reset mid-run ([`crate::expander_watch`]). Which
//! part answers -
//! INA238 or INA228 - is the channel's, read at configure time
//! ([`crate::drivers::ina`]); the poll only asks for a [`Sample`].
//!
//! [`Sample`]: crate::drivers::Sample
//!
//! Everything a status bit says comes from this cycle, so a bit cannot
//! be stale: the only sticky ones are the latches (OV, power limit),
//! which ADR 0002 decision 7 says are never cleared automatically. The
//! exceptions are the two start-up artifacts of the module's OV
//! comparator: decision 7b, armed from here and fired by the sequencer
//! ([`crate::power_up_clear`]), and decision 7c, which the sequencer
//! does at every rail switch-on ([`crate::switch_on_blank`]).

use granite_proto::{CrossCheck, EventKind, EventTarget, SEGMENT_CHANNELS, SlotStatus};

use crate::device::Devices;
use crate::drivers::expander::{self, In, Inputs, Out};
use crate::drivers::ina::DIAG_POL;
use crate::log::level;
use crate::model::RetryWindow;
use crate::plane::Plane;
use crate::unit_link::LinkEvent;

/// The unit input monitor's period \[ms\] (2 Hz).
pub const UNIT_POLL_MS: u64 = 500;

/// The ID ADCs' period \[ms\] (1 Hz).
pub const ID_POLL_MS: u64 = 1_000;

impl Plane {
    /// One poll cycle over every present unit.
    pub(crate) fn poll_cycle<D: Devices>(&mut self, dev: &mut D) {
        let unit_due = self.now_ms >= self.next_unit_poll_ms;
        if unit_due {
            self.next_unit_poll_ms = self.now_ms + UNIT_POLL_MS;
        }
        let ids_due = self.now_ms >= self.next_id_poll_ms;
        if ids_due {
            self.next_id_poll_ms = self.now_ms + ID_POLL_MS;
        }

        for ch in 0..SEGMENT_CHANNELS {
            if self.channels[ch].link.configure_due(self.now_ms) {
                self.configure_unit(dev, ch);
                continue;
            }
            if !self.channels[ch].link.writable() {
                continue;
            }
            if let Err(e) = self.mux.select(dev.bus(), ch as u8) {
                self.segment_error(dev, ch, e);
                continue;
            }
            if let Err(e) = self.poll_unit(dev, ch, unit_due, ids_due) {
                self.segment_error(dev, ch, e);
            } else {
                self.link_event(ch, LinkEvent::Polled);
            }
        }
    }

    /// Everything on one selected channel.
    fn poll_unit<D: Devices>(
        &mut self,
        dev: &mut D,
        ch: usize,
        unit_due: bool,
        ids_due: bool,
    ) -> crate::device::DevResult<()> {
        // Before anything is read off the part, whether it still holds
        // the configuration the plane gave it: one short read a second
        // ([`crate::expander_watch`]). A unit that had to be
        // re-configured has no usable samples this cycle.
        if self.channels[ch].link.check_due(self.now_ms) && self.check_unit_config(dev, ch)? {
            return Ok(());
        }

        let inputs = self.expanders[ch].read_inputs(dev.bus())?;

        // A slot the plane holds off whose rail is up: the symptom an
        // expander that lost its configuration leaves behind, because
        // its OFF line is an input again and falls to its pull-down
        // (bench, 2026-12-01). The configuration registers are read
        // back at once rather than at the next periodic check, at most
        // once a second per unit, and before this sample is used for
        // anything: a repair makes it void for both slots.
        let up_while_off = (0..2usize).any(|half| {
            self.intended.off((2 * ch + half) as u8)
                && inputs.get(expander::in_line(half == 1, In::Pgd))
        });
        if up_while_off && self.pgd_check_allowed(ch) && self.check_unit_config(dev, ch)? {
            return Ok(());
        }

        // The unit's own hot-swap, from P27. The LM5069-2 retries by
        // itself for ever, so the latch is the firmware's
        // ([`crate::unit_latch`], ADR 0005 decision 3): U_PGD low with
        // the bus in range is a unit fault and the core holds U_OFF
        // high, U_PGD low with the bus out of range is the bus.
        let u_pgd = inputs.get(expander::LINE_U_PGD);
        self.judge_unit_hot_swap(dev, ch, u_pgd);
        self.units[ch].status = self.unit_hot_swap_status(ch, u_pgd);

        // The unit's input stage just (re)started: the module's OV
        // comparator glitched its OV_KILL low while its own supply came
        // up, after the unit's RC power-on clear was over, so both slots
        // may be latched for no fault at all. One LCLR pulse per slot
        // follows, once ([`crate::power_up_clear`]).
        if self.power_up_clear[ch].sample(self.now_ms, u_pgd) {
            self.note(level::INFO, "unit input up, latch clear due", Some(ch as u32));
        }

        for half in 0..2usize {
            self.poll_slot(dev, ch, half, inputs)?;
        }

        if unit_due {
            let sample = self.unit_monitor(ch).sample(dev.bus())?;
            self.units[ch].volts = sample.volts;
            self.units[ch].amps = sample.amps;
            self.units[ch].watts = sample.watts;
            self.units[ch].temperature = sample.temperature;
        }
        if ids_due {
            self.read_ids(dev, ch);
        }
        Ok(())
    }

    /// One slot's expander lines, monitor and derived status.
    fn poll_slot<D: Devices>(
        &mut self,
        dev: &mut D,
        ch: usize,
        half: usize,
        inputs: Inputs,
    ) -> crate::device::DevResult<()> {
        let slot = 2 * ch + half;
        let b = half == 1;
        let exp = self.expanders[ch];

        let pgd = inputs.get(expander::in_line(b, In::Pgd));
        let pg = inputs.get(expander::in_line(b, In::Pg));
        let lq = inputs.get(expander::in_line(b, In::Lq));
        let ovk = inputs.get(expander::in_line(b, In::Ovk));
        // The opto pulls the line low while the host's LED is lit
        // (unit.py U8).
        let lit = !inputs.get(expander::in_line(b, In::Led));

        let was = self.slots[slot].status;
        let enabled = !self.intended.off(slot as u8);

        if !enabled && pgd {
            // The read-back in `poll_unit` found the configuration
            // intact, now or inside the last second: the lost
            // configuration is not the explanation and something else
            // carries the rail. The ring says so once.
            self.powered_while_off(slot);
        } else {
            self.clear_powered_while_off(slot);
        }

        // A PGD drop while the slot is enabled is a retry (ADR 0002
        // decision 7); the hot-swap retries by itself, the plane only
        // counts.
        if was.contains(SlotStatus::PGD) && !pgd && enabled && !lq {
            let policy = self.config.retry[slot];
            let retry = self.slots[slot].retry.drop_seen(self.now_ms, &policy);
            self.slots[slot].retry = retry;
            self.raise(EventTarget::Slot(slot as u8), EventKind::PgdLost);
            if matches!(retry, RetryWindow::Tripped { .. }) {
                self.note(level::ERROR, "retry limit, slot off", Some(slot as u32));
                self.raise(EventTarget::Slot(slot as u8), EventKind::RetryLimitReached);
                self.set_slot_off(dev, slot as u8, true);
            }
        }
        if !was.contains(SlotStatus::TRIPPED) && lq {
            self.note(level::ERROR, "slot tripped", Some(slot as u32));
            self.raise(EventTarget::Slot(slot as u8), EventKind::Tripped);
        }

        // The hold of ADR 0002 decision 7d: while OFF is high LCLR is
        // high too, so the latch cannot be set. One that reads set
        // anyway is a stuck latch or a broken LCLR path, and the ring
        // says so once.
        let held_off = exp.get_output(expander::out_line(b, Out::Off))
            && exp.get_output(expander::out_line(b, Out::Lclr));
        if lq && held_off {
            if !self.latched_off_was_noted(slot) {
                self.note(level::ERROR, "tripped while off", Some(slot as u32));
                self.set_latched_off_noted(slot, true);
            }
        } else {
            self.set_latched_off_noted(slot, false);
        }

        // DIAG_ALRT only when the ALERT node changed: the slot monitor's
        // alert is one of the three open-drain sources on OVK, and
        // DIAG_ALRT is what tells a power trip from the module's own
        // OV_KILL (unit.py U3).
        if !ovk && self.ovk_was_high(slot) {
            let ina = self.slot_monitor(ch, half);
            if let Ok(diag) = ina.diag_alrt(dev.bus())
                && diag & DIAG_POL != 0
            {
                self.note(level::ERROR, "power limit trip", Some(slot as u32));
                self.raise(EventTarget::Slot(slot as u8), EventKind::PowerLimitTrip);
                self.slots[slot].status |= SlotStatus::POWER_LIMIT_TRIPPED;
            }
        }
        self.set_ovk_high(slot, ovk);

        let sample = self.slot_monitor(ch, half).sample(dev.bus())?;
        self.slots[slot].take_sample(self.now_ms, sample);

        let blink = self.config.blink;
        if self.slots[slot].led.sample(self.now_ms, lit, &blink) {
            self.raise(EventTarget::Slot(slot as u8), EventKind::LedChanged);
        }

        // Status bits that are a function of the sample, not of
        // history. The sticky ones are kept from the status as it
        // stands *now* and not from `was`: the power-limit trip may
        // have been set a few lines up, by this very cycle's DIAG_ALRT,
        // and PRESENT and ID_FAULT come from the ID ADC on its own 1 Hz
        // schedule (ADR 0002 decisions 5 and 7e).
        let retrying = self.slots[slot].retry.count() > 0 && !pgd && enabled;
        let keep = self.slots[slot].status.bits()
            & (SlotStatus::PRESENT | SlotStatus::POWER_LIMIT_TRIPPED | SlotStatus::ID_FAULT).bits();
        self.slots[slot].status = SlotStatus::from_bits(keep)
            .set(SlotStatus::ENABLED, enabled)
            .set(SlotStatus::PGD, pgd)
            .set(SlotStatus::MODULE_PGOOD, pg)
            .set(SlotStatus::TRIPPED, lq)
            .set(SlotStatus::RETRYING, retrying)
            .set(
                SlotStatus::SEQUENCE_RUNNING,
                self.sequences[slot].running(),
            )
            .set(SlotStatus::MODULE_RUN_OFF, self.intended.runoff(slot as u8))
            .set(SlotStatus::DISARMED, self.intended.disarm(slot as u8));

        // Cross-checks: a lit LED with no current, or on a slot that is
        // commanded off, means the wiring or the module is not what the
        // plane thinks.
        let shows = self.slots[slot].led.shows_light();
        self.slots[slot].cross = self.slots[slot]
            .cross
            .set(CrossCheck::LED_AT_ZERO_CURRENT, shows && sample.amps == 0)
            .set(CrossCheck::LED_WHILE_OFF, shows && !enabled);

        // A module that came or went changes the ID reading, so the
        // 1 Hz schedule is pulled forward to the next cycle (ADR 0002
        // decision 5: "ID ADCs at 1 Hz and on a PG / presence change").
        if was.contains(SlotStatus::MODULE_PGOOD) != pg {
            self.next_id_poll_ms = self.now_ms;
        }

        // Rail transitions are events in their own right, and this is
        // the only place that raises them: `slot_on` and `slot_off` are
        // the rail's edge, whatever moved it - a CTRL 0x40 enable, a
        // sequence's cut, a retry limit, a trip latch or the bus itself.
        // A command raises nothing of its own; its result travels in
        // STATUS 0x16 (ADR 0002 decision 8).
        if was.contains(SlotStatus::PGD) != pgd {
            let kind = if pgd {
                EventKind::SlotOn
            } else {
                EventKind::SlotOff
            };
            self.raise(EventTarget::Slot(slot as u8), kind);
        }
        Ok(())
    }

    /// Whether OVK read high on the last cycle, kept out of the wire
    /// status word because the link has no bit for it.
    fn ovk_was_high(&self, slot: usize) -> bool {
        self.ovk_high & (1 << slot) != 0
    }

    /// Remember this cycle's OVK level.
    fn set_ovk_high(&mut self, slot: usize, high: bool) {
        if high {
            self.ovk_high |= 1 << slot;
        } else {
            self.ovk_high &= !(1u8 << slot);
        }
    }

    /// Whether "tripped while off" has already been said for this slot
    /// (ADR 0002 decision 7d).
    fn latched_off_was_noted(&self, slot: usize) -> bool {
        self.latched_off_noted & (1 << slot) != 0
    }

    /// Remember whether it has.
    fn set_latched_off_noted(&mut self, slot: usize, noted: bool) {
        if noted {
            self.latched_off_noted |= 1 << slot;
        } else {
            self.latched_off_noted &= !(1u8 << slot);
        }
    }
}
