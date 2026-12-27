//! Discovery, the 2 s re-scan and the stuck-bus recovery (ADR 0002
//! decision 4).
//!
//! At boot and then every [`RESCAN_MS`] for the channels that have no
//! unit: select channel k, probe the expander at 0x22. A unit is present
//! when the expander acknowledges; its monitors and ADCs are then
//! probed and their absence is a unit fault, not "no unit". A monitor
//! that answers also gets its DEVICE_ID read, which is what says
//! whether it is an INA238 or an INA228 ([`crate::drivers::ina`]).
//!
//! A present unit that NAKs twice in a row is lost (event), and its
//! channel goes back on the re-scan. Where a channel stands is
//! [`crate::unit_link`]'s to say. A unit that appears or comes back
//! is configured from scratch and then put back in its intended state:
//! a slot that was OFF goes back OFF. While the unit had no 3V3 its
//! slots were ON, which is the hardware default and cannot be avoided;
//! the "unit reset seen" event records it.
//!
//! A channel whose bus stays stuck gets nine SCL clocks, then a MUX_RST
//! pulse, then it is skipped until the next re-scan.

use granite_proto::{EventKind, EventTarget, SEGMENT_CHANNELS, SlotStatus, UnitStatus};

use crate::device::{DeviceError, DevResult, Devices, SegmentBus};
use crate::drivers::expander::{self, Expander};
use crate::drivers::ina::{self, Ina};
use crate::drivers::IdAdc;
use crate::log::{Part, level};
use crate::plane::Plane;
use crate::unit_link::{LinkEvent, RELAPSES_TO_FORGET, UnitLink};

/// How often a channel without a unit is probed again.
pub const RESCAN_MS: u64 = 2_000;

/// NAKs in a row that make a present unit lost.
pub const LOST_AFTER_NAKS: u8 = 2;

/// Index of the unit input's monitor in [`Channel::ina`]; 0 and 1 are
/// the slots.
pub const UNIT_MONITOR: usize = 2;

/// Discovery state of one mux channel.
#[derive(Debug, Clone, Copy)]
pub struct Channel {
    /// Where the plane stands with the unit ([`crate::unit_link`]).
    pub link: UnitLink,
    /// Which part answers at each of the unit's three monitor
    /// addresses - slot A, slot B, the unit input - read from DEVICE_ID
    /// by [`Plane::configure_unit`]. An FD batch 1 unit has three
    /// INA238s, a batch 2 unit three INA228s; the plane makes nothing
    /// of a unit that mixes them.
    pub ina: [ina::Kind; 3],
    /// How many of the unit's three monitors answered while its expander
    /// did not, as last logged ([`Plane::note_silent_expander`]).
    pub silent_monitors: Option<u8>,
}

impl Default for Channel {
    fn default() -> Self {
        Channel::new()
    }
}

impl Channel {
    /// A channel nothing has answered on yet.
    pub const fn new() -> Self {
        Channel {
            link: UnitLink::new(),
            ina: [ina::Kind::Ina238; 3],
            silent_monitors: None,
        }
    }
}

impl Plane {
    /// Probe the channels that are not polled, and recover the stuck
    /// ones. `force` ignores the re-scan timer (boot).
    pub(crate) fn scan_channels<D: Devices>(&mut self, dev: &mut D, force: bool) {
        for ch in 0..SEGMENT_CHANNELS {
            let link = self.channels[ch].link;
            if !link.scan_due(self.now_ms) && !(force && link.scanning()) {
                continue;
            }
            match self.probe_channel(dev, ch) {
                Ok(true) => {
                    self.link_event(ch, LinkEvent::Found);
                    self.configure_unit(dev, ch);
                }
                Ok(false) => {
                    self.link_event(ch, LinkEvent::Nak);
                    self.note_silent_expander(dev, ch);
                }
                Err(e) => self.segment_error(dev, ch, e),
            }
        }
    }

    /// Select the channel and probe 0x22. `Ok(false)` is "no unit".
    fn probe_channel<D: Devices>(&mut self, dev: &mut D, ch: usize) -> DevResult<bool> {
        self.mux.select(dev.bus(), ch as u8)?;
        let mut probe = Expander::new();
        match probe.probe(dev.bus()) {
            Ok(()) => Ok(true),
            Err(DeviceError::Nak) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// The expander on the selected channel does not answer: say how
    /// many of the unit's monitors do, once and again when it changes.
    ///
    /// They share the expander's segment and 3V3 but not its /RESET. All
    /// three answering points at the expander or EXP_RSTN, none of them
    /// at the segment, the joint or the 3V3. A channel that never had a
    /// unit and where nothing answers is an empty position: no line.
    fn note_silent_expander<D: Devices>(&mut self, dev: &mut D, ch: usize) {
        let mut answered = 0u8;
        for monitor in [
            Ina::slot(false, ina::Kind::default()),
            Ina::slot(true, ina::Kind::default()),
            Ina::unit(ina::Kind::default()),
        ] {
            match monitor.manufacturer_id(dev.bus()) {
                Ok(_) => answered += 1,
                Err(DeviceError::Nak) => {}
                // A segment in trouble is the next probe's to handle.
                Err(_) => return,
            }
        }
        let empty = answered == 0 && matches!(self.channels[ch].link, UnitLink::Absent { .. });
        if empty || self.channels[ch].silent_monitors == Some(answered) {
            return;
        }
        self.channels[ch].silent_monitors = Some(answered);
        self.note_parts(
            level::WARN,
            &[
                Part::Text("unit "),
                Part::Digit(ch as u8),
                Part::Text(" 0x22 silent, ina "),
                Part::Digit(answered),
                Part::Text("/3"),
            ],
        );
    }

    /// Move a channel's [`UnitLink`] on, and do what leaving the poll
    /// means for the model.
    pub(crate) fn link_event(&mut self, ch: usize, event: LinkEvent) {
        let link = self.channels[ch].link.step(self.now_ms, event);
        self.channels[ch].link = link;
        if matches!(link, UnitLink::Lost { .. }) && self.unit_present(ch) {
            self.unit_lost(ch);
        }
    }

    /// A unit that was in use has stopped answering: take back what the
    /// model claims about it, and say so.
    fn unit_lost(&mut self, ch: usize) {
        self.units[ch].status |= UnitStatus::LOST;
        self.units[ch].times_lost = self.units[ch].times_lost.saturating_add(1);
        self.forget_unit(ch);
        self.mux.invalidate();
        self.note(level::WARN, "unit lost", Some(ch as u32));
        self.raise(EventTarget::Unit(ch as u8), EventKind::UnitLost);
    }

    /// Stop claiming anything about a unit and its slots.
    fn forget_unit(&mut self, ch: usize) {
        self.units[ch].mark_absent();
        for half in 0..2usize {
            self.slots[2 * ch + half].mark_absent();
            // Nothing is known about what is in the slot any more, so
            // the ID verdict goes back to unknown and a switch-on waits
            // for a fresh read (ADR 0002 decision 7e).
            self.slot_id[2 * ch + half].forget();
        }
    }

    /// Give the expander its configuration and the intended latch, on
    /// the unit's channel.
    fn configure_expander<D: Devices>(&mut self, dev: &mut D, ch: usize) -> DevResult<bool> {
        self.mux.select(dev.bus(), ch as u8)?;
        let latch = self.intended_latch(ch);
        let mut expander = Expander::new();
        let at_defaults = expander.configure(dev.bus(), latch)?;
        self.expanders[ch] = expander;
        Ok(at_defaults)
    }

    /// Configure a unit's expander, monitors and ADCs, then re-apply the
    /// intended state. This is what a unit in [`UnitLink::Configuring`]
    /// or [`UnitLink::Relapsed`] gets, and what takes it out of there.
    ///
    /// The expander write order is the one thing here that is not
    /// interchangeable: [`Expander::configure`] writes the released
    /// output latches, then the direction registers, then the intended
    /// latch (ADR 0002 decision 3 step 2 before step 3).
    ///
    /// Only here does a unit become present: one that acknowledges its
    /// address and takes no configuration is of no use to anybody.
    /// Whether it came back at its hardware defaults is its expander's
    /// own configuration registers to say, not this channel's history: a
    /// unit can be lost to a cable glitch without ever losing its 3V3.
    pub(crate) fn configure_unit<D: Devices>(&mut self, dev: &mut D, ch: usize) {
        let again = matches!(self.channels[ch].link, UnitLink::Relapsed { .. });
        let at_defaults = match self.configure_expander(dev, ch) {
            Ok(at_defaults) => at_defaults,
            Err(e) => {
                self.units[ch].status = self.units[ch].status.without(UnitStatus::EXPANDER_OK);
                self.segment_error(dev, ch, e);
                return;
            }
        };
        if !self.unit_present(ch) {
            self.channels[ch].silent_monitors = None;
            self.units[ch].status |= UnitStatus::PRESENT;
            self.units[ch].status = self.units[ch].status.without(UnitStatus::LOST);
            self.note(level::INFO, "unit present", Some(ch as u32));
            self.raise(EventTarget::Unit(ch as u8), EventKind::UnitPresent);
        }
        // All-inputs configuration registers mean the expander came back
        // at its hardware defaults: every slot was ON while it did. That
        // cannot be avoided; the event records it. A repair that did not
        // hold is the same reset, said already.
        if at_defaults && !again {
            self.units[ch].status |= UnitStatus::RESET_SEEN;
            self.raise(EventTarget::Unit(ch as u8), EventKind::UnitResetSeen);
            self.note(level::WARN, "unit reset seen", Some(ch as u32));
        }

        // The two slot monitors and the unit's own. The unit input's
        // limit is 0: its ALERT is not wired (uinput.py).
        let mut monitors_ok = true;
        for half in 0..2usize {
            let slot = 2 * ch + half;
            let limit = self.config.power_limit[slot];
            if self.configure_monitor(dev, ch, half, limit) {
                self.slots[slot].power_limit = limit;
            } else {
                monitors_ok = false;
            }
        }
        let unit_ok = self.configure_monitor(dev, ch, UNIT_MONITOR, 0);
        self.units[ch].status = self
            .units[ch]
            .status
            .set(UnitStatus::INPUT_INA238_OK, unit_ok);
        if !monitors_ok || !unit_ok {
            self.note(level::WARN, "unit monitor missing", Some(ch as u32));
        }

        // The ID ADCs, so a module's presence is known before the first
        // sequence can ask about it.
        self.read_ids(dev, ch);

        // Whether the part still holds what it was given: at its
        // defaults again this soon (milliseconds) means it resets many
        // times a second, and what it was told to drive it does not.
        let relapsed = self.expanders[ch].read_config(dev.bus()) == Ok(expander::CONFIG_RESET);
        self.units[ch].status = self
            .units[ch]
            .status
            .set(UnitStatus::EXPANDER_OK, !relapsed);
        if !relapsed {
            self.link_event(ch, LinkEvent::Configured);
            return;
        }
        if !again {
            self.note(level::WARN, "unit reset again at once", Some(ch as u32));
        }
        self.link_event(ch, LinkEvent::Relapsed);
        if matches!(self.channels[ch].link, UnitLink::Relapsed { tries: RELAPSES_TO_FORGET, .. }) {
            // It has not been polled for the better part of a second:
            // no reading is better than an old one.
            for half in 0..2usize {
                self.slots[2 * ch + half].mark_absent();
            }
        }
    }

    /// One of a unit's three monitors: probe it, learn which part it is
    /// and configure it. False is a monitor that is not there or would
    /// not take its configuration.
    ///
    /// `index` is 0 / 1 for the slots and [`UNIT_MONITOR`] for the unit
    /// input. The INA228 of an FD batch 2 unit answers the same
    /// register map as the INA238 but scales differently, so DEVICE_ID
    /// is read once here and the kind kept on the channel; the poll's
    /// conversions then need no bus traffic to know it. An id this
    /// driver does not know gets one log line and is read as an INA238,
    /// which is what the plane did before the INA228 existed.
    fn configure_monitor<D: Devices>(
        &mut self,
        dev: &mut D,
        ch: usize,
        index: usize,
        limit: u16,
    ) -> bool {
        let at = |kind| match index {
            0 => Ina::slot(false, kind),
            1 => Ina::slot(true, kind),
            _ => Ina::unit(kind),
        };
        let probe = at(ina::Kind::default());
        if !probe
            .manufacturer_id(dev.bus())
            .is_ok_and(|id| id == ina::MANUFACTURER_ID)
        {
            return false;
        }
        match probe.device_kind(dev.bus()) {
            Ok((_, Some(kind))) => self.channels[ch].ina[index] = kind,
            Ok((id, None)) => {
                self.channels[ch].ina[index] = ina::Kind::default();
                self.note(level::WARN, "ina device id unknown", Some(id as u32));
            }
            Err(_) => return false,
        }
        at(self.channels[ch].ina[index])
            .configure(dev.bus(), limit)
            .is_ok()
    }

    /// One slot's monitor, of whatever kind this channel's is.
    pub(crate) fn slot_monitor(&self, ch: usize, half: usize) -> Ina {
        Ina::slot(half == 1, self.channels[ch].ina[half])
    }

    /// One unit input's monitor, of whatever kind it is.
    pub(crate) fn unit_monitor(&self, ch: usize) -> Ina {
        Ina::unit(self.channels[ch].ina[UNIT_MONITOR])
    }

    /// Read both slots' ID ADCs on a selected channel.
    ///
    /// The reading is also the slot-fault rule of ADR 0002 decision 7e:
    /// an ID that is open, shorted or out of the ID table is fed to
    /// [`crate::id_guard`], which is what refuses the next switch-on and,
    /// after [`crate::id_guard::BAD_READS_TO_CUT`] such reads in a row,
    /// has the sequencer cut a slot that is on. A read *error* is not an
    /// open ID: it is counted as a segment error and leaves the verdict
    /// and the streak alone, so the streak is over successful reads.
    ///
    /// While a streak is being confirmed the ID schedule is pulled
    /// forward to the next bus cycle, the same way a PG change pulls it
    /// (ADR 0002 decision 5), so the remaining reads come 50 ms apart
    /// instead of a second apart.
    pub(crate) fn read_ids<D: Devices>(&mut self, dev: &mut D, ch: usize) {
        for half in 0..2usize {
            let slot = 2 * ch + half;
            match IdAdc::slot(half == 1).read_id(dev.bus()) {
                Ok(counts) => {
                    self.slots[slot].module_id_raw = counts;
                    self.slots[slot].module_class = crate::drivers::idadc::module_class(counts);
                    let present = !crate::drivers::idadc::is_empty(counts);
                    self.slot_id[slot].read(crate::drivers::idadc::id_valid(counts));
                    let fault = self.slot_id[slot].is_fault();
                    self.slots[slot].status = self.slots[slot]
                        .status
                        .set(SlotStatus::PRESENT, present)
                        .set(SlotStatus::ID_FAULT, fault);
                    if self.slot_id[slot].confirming() {
                        self.next_id_poll_ms = self.now_ms;
                    }
                }
                Err(e) => self.count_segment_error(ch, e),
            }
        }
    }

    /// Handle an error from a channel: count it, and recover a stuck
    /// bus.
    pub(crate) fn segment_error<D: Devices>(&mut self, dev: &mut D, ch: usize, e: DeviceError) {
        self.count_segment_error(ch, e);
        match e {
            DeviceError::Nak => self.link_event(ch, LinkEvent::Nak),
            DeviceError::Stuck => {
                // Nine clocks, then the mux, then leave the channel
                // alone until the re-scan.
                let _ = dev.bus().unstick();
                let _ = self.mux.reset(dev.bus());
                self.link_event(ch, LinkEvent::Stuck);
                self.forget_unit(ch);
                self.note(level::ERROR, "segment stuck", Some(ch as u32));
            }
            _ => {
                self.mux.invalidate();
                self.link_event(ch, LinkEvent::Nak);
            }
        }
    }

    /// Count one error against a channel (STATUS 0x1A, UNIT 0x35).
    ///
    /// A NAK while *probing* an absent channel never reaches this: it is
    /// absence and [`Plane::probe_channel`] turns it into `Ok(false)`. A
    /// NAK from a part of a unit that is present does, because then
    /// something that should answer did not.
    pub(crate) fn count_segment_error(&mut self, ch: usize, _e: DeviceError) {
        self.units[ch].segment_errors = self.units[ch].segment_errors.saturating_add(1);
    }

    /// The expander output latch the intended state asks for on unit
    /// `ch`.
    ///
    /// An off slot carries LCLR with its OFF line: that is the hold of
    /// ADR 0002 decision 7d, and it belongs here so that boot, the
    /// intended-state re-application of decision 3 and the expander
    /// reset of CTRL 0x4D all come back holding it. The write is
    /// glitch-free for the same reason the OFF bit is
    /// ([`Expander::configure`]).
    pub(crate) fn intended_latch(&self, ch: usize) -> [u8; 3] {
        let mut latch = [0u8; 3];
        let mut set = |line: u8| latch[(line >> 3) as usize] |= 1 << (line & 7);
        for half in 0..2u8 {
            let slot = (2 * ch) as u8 + half;
            let b = half == 1;
            if self.intended.off(slot) {
                set(expander::out_line(b, expander::Out::Off));
                set(expander::out_line(b, expander::Out::Lclr));
            }
            if self.intended.runoff(slot) {
                set(expander::out_line(b, expander::Out::Runoff));
            }
            if self.intended.disarm(slot) {
                set(expander::out_line(b, expander::Out::Disarm));
            }
        }
        if self.intended.u_off(ch as u8) {
            set(expander::LINE_U_OFF);
        }
        latch
    }
}
