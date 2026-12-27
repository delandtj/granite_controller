//! The configuration read-back that catches a unit expander which
//! reset or browned out *mid-run* (bench, 2026-11-30 / 12-01).
//!
//! Until this module the plane only ever asked whether an expander was
//! at its hardware defaults at two moments: at discovery and after an
//! I2C error. An expander
//! that loses its configuration while answering normally falls through
//! both: it keeps acknowledging, so nothing is lost and nothing is
//! re-configured, and the plane goes on writing OFF into output
//! registers whose pins are inputs again. At the TCA6424A's defaults
//! every pin *is* an input, so on this board every slot's OFF line
//! falls to its 100k pull-down (slot ON) and RUNOFF with it (module
//! running) - see power/pp-48-fd/tools/sch/blocks/unit.py. The bench
//! case: three slots the plane held off came back up, `power_off`
//! answered "rail cut", and the slot monitors read 48 V with the state
//! saying "off" until the plane was rebooted.
//!
//! So the plane reads Configuration Port 0-2 back and compares them
//! with what [`crate::drivers::Expander::configure`] wrote. One short
//! I2C read per unit per second ([`EXP_CHECK_MS`]), on the poll cycle's
//! own schedule, plus one more when a slot that is intended off shows
//! PGD high - the symptom the lost configuration leaves behind, and the
//! one case worth spending a second read-back on at once rather than
//! waiting out the periodic one.
//!
//! What a mismatch means is "unit reset seen", exactly as a unit that
//! came back at its defaults means it: the status bit, the event, the
//! log line, and [`crate::plane::Plane::configure_unit`] to put the
//! intended latch back. Nothing here writes a pin of its own, so the
//! ordering rules of ADR 0002 decision 6 (never RUNOFF without DISARM,
//! LCLR with OFF) stay in the one place that knows them,
//! [`crate::plane::Plane::wanted_latch`].

use granite_proto::{EventKind, EventTarget, ResultCode, UnitStatus};

use crate::device::{DevResult, Devices};
use crate::drivers::expander;
use crate::log::{Part, level};
use crate::model::POLL_PERIOD_MS;
use crate::plane::Plane;
use crate::unit_link::LinkEvent;

/// How often a present unit's configuration registers are read back
/// \[ms\].
///
/// The same figure rate-limits the PGD-driven check, so a stuck PGD on
/// an intended-off slot costs at most two of these reads a second on
/// one unit instead of one every 50 ms cycle.
pub const EXP_CHECK_MS: u64 = 1_000;

/// How long an intended-off slot may read PGD high, with its expander's
/// configuration intact, before the log ring says so \[ms\].
pub const POWERED_WHILE_OFF_MS: u32 = 1_000;

impl Plane {
    /// Read one unit's configuration registers back and, when they are
    /// not what [`crate::drivers::Expander::configure`] wrote twice in a
    /// row, treat it as a unit reset: fail any press on the unit, say so, and
    /// re-configure.
    ///
    /// True means the unit was re-configured, which makes this cycle's
    /// samples of it stale: the caller stops polling it and the next
    /// cycle reads it fresh.
    ///
    /// The channel must already be selected on the mux; both callers
    /// are inside [`Plane::poll_cycle`], which selects it.
    pub(crate) fn check_unit_config<D: Devices>(
        &mut self,
        dev: &mut D,
        ch: usize,
    ) -> DevResult<bool> {
        let first = self.expanders[ch].read_config(dev.bus())?;
        if first == expander::CONFIG_BYTES {
            self.config_read_good(ch);
            return Ok(false);
        }

        // The same registers once more before anything is done about it:
        // a second read that is right means the first was a bad read,
        // not a reset, and no sequence has to end for that. A read that
        // is not acknowledged is no answer, so it gets one more try.
        let again = match self.expanders[ch].read_config(dev.bus()) {
            Ok(config) => Ok(config),
            Err(_) => self.expanders[ch].read_config(dev.bus()),
        };
        // A part that reset reads FFFFFF both times; anything else is
        // worth a line of its own.
        if first != expander::CONFIG_RESET || again != Ok(expander::CONFIG_RESET) {
            let second = match &again {
                Ok(bytes) => Part::Hex(bytes),
                Err(_) => Part::Text("error"),
            };
            self.note_parts(
                level::WARN,
                &[
                    Part::Text("unit cfg "),
                    Part::Digit(ch as u8),
                    Part::Text(" "),
                    Part::Hex(&first),
                    Part::Text(" then "),
                    second,
                ],
            );
        }
        let config = again?;
        if config == expander::CONFIG_BYTES {
            self.config_read_good(ch);
            return Ok(false);
        }

        // A press is released first, the same way CTRL 0x4D does it: the
        // part has forgotten its photoMOS outputs, and a sequence that
        // goes on counting would hold a button nothing is pressing.
        for half in 0..2usize {
            let slot = (2 * ch + half) as u8;
            let seq = &self.sequences[slot as usize];
            if seq.running() && !seq.waits_in_stagger() {
                self.finish(slot, ResultCode::Failed);
            }
        }

        // At the hardware defaults `configure_unit` recognises the case
        // itself and raises the event; any other mismatch it would take
        // for a configured part, so this is where that one gets raised.
        if config != expander::CONFIG_RESET {
            self.units[ch].status |= UnitStatus::RESET_SEEN;
            self.raise(EventTarget::Unit(ch as u8), EventKind::UnitResetSeen);
        }
        self.link_event(ch, LinkEvent::ConfigLost);
        self.configure_unit(dev, ch);
        Ok(true)
    }

    /// The configuration read back right. Only the periodic read-back
    /// puts the next one out: a PGD-driven one is an extra.
    fn config_read_good(&mut self, ch: usize) {
        if self.channels[ch].link.check_due(self.now_ms) {
            self.link_event(ch, LinkEvent::ConfigGood);
        }
    }

    /// Whether a PGD-driven read-back of unit `ch` is allowed now, and
    /// claim it if it is.
    pub(crate) fn pgd_check_allowed(&mut self, ch: usize) -> bool {
        if self.now_ms < self.next_pgd_check_ms[ch] {
            return false;
        }
        self.next_pgd_check_ms[ch] = self.now_ms + EXP_CHECK_MS;
        true
    }

    /// One cycle of a slot that is intended off and reads PGD high with
    /// its expander's configuration intact.
    ///
    /// Then the lost configuration is not the explanation and something
    /// else carries the rail: a wedged OFF line, a shorted MOSFET gate,
    /// a cable. The ring says it once per occurrence, like "tripped
    /// while off" does, because the poll would otherwise say it at
    /// 20 Hz. No event of its own: the rail's own edge already went out
    /// as `slot_on`, and SLOT 0x20 carries `!ENABLED` with `PGD` every
    /// poll, which is what granite-core turns into the
    /// `powered_while_off` node fault.
    pub(crate) fn powered_while_off(&mut self, slot: usize) {
        let dwell = self.powered_while_off_ms[slot].saturating_add(POLL_PERIOD_MS);
        self.powered_while_off_ms[slot] = dwell;
        if dwell >= POWERED_WHILE_OFF_MS && self.powered_while_off_noted & (1 << slot) == 0 {
            self.powered_while_off_noted |= 1 << slot;
            self.note(level::ERROR, "powered while off", Some(slot as u32));
        }
    }

    /// The slot is off as it should be: forget the dwell and the note.
    pub(crate) fn clear_powered_while_off(&mut self, slot: usize) {
        self.powered_while_off_ms[slot] = 0;
        self.powered_while_off_noted &= !(1u8 << slot);
    }
}
