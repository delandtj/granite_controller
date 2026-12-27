//! Hardware-free core of the Granite plane firmware.
//!
//! See `firmware/docs/adr/0002-plane-core-firmware.md`: that ADR is the
//! authority for the behaviour, and every module here points at the
//! decision it implements. This crate holds everything that can be
//! reasoned about and tested without a board, so the same code runs on
//! the STM32G070 (the plane binary; rev D's is
//! `attic/firmware/plane-fw`), on the host (its own tests) and inside
//! granite-sim's fake plane.
//!
//! - [`device`]: the small synchronous traits the firmware fills in
//!   (segment bus, core pins, backup registers, config pages, DFU slot).
//!   Nothing else in the crate touches hardware.
//! - [`drivers`]: TCA9548A, TCA6424A, INA238 / INA228 and ADC121C027 over
//!   [`device::SegmentBus`], including the unit board's expander line
//!   map.
//! - [`model`]: the per-slot and per-unit model the poll cycle fills and
//!   the link reads, in the wire's own units.
//! - [`backup`] / [`config`]: the intended state in the TAMP registers,
//!   and the config in the two CONFIG pages.
//! - [`discovery`] / [`poll`]: finding the units, keeping them, and the
//!   20 Hz / 2 Hz / 1 Hz schedule.
//! - [`expander_watch`]: the once-a-second read-back of each unit
//!   expander's configuration registers, which is what catches one that
//!   reset or browned out mid-run and let its slots come back on.
//! - [`sequencer`]: the slot actions, their timing and the PRESS_TRIG
//!   toggling that bounds a press.
//! - [`unit_latch`]: the firmware latch that holds a faulted unit
//!   hot-swap off, since the LM5069-2 would retry for ever.
//! - [`power_up_clear`]: the one LCLR pulse per slot that follows a
//!   unit's input coming up, because the module's OV comparator glitches
//!   while its own supply starts.
//! - [`switch_on_blank`]: the same glitch at every *switch-on* of a
//!   slot's rail, blanked by holding LCLR across the first 100 ms of the
//!   module's start-up - and, since ADR 0002 decision 7d, LCLR held for
//!   as long as a slot's OFF line is high, because the module of a
//!   switched-off slot can pull OV_KILL at any moment.
//! - [`id_guard`]: the module ID as the condition for a slot carrying
//!   power - a switch-on refused while the ID reads open, shorted or out
//!   of the table, and a running slot cut when it starts to.
//! - [`link`] / [`update`] / [`events`] / [`log`]: the controller link,
//!   the firmware update, the event ring and the log ring.
//! - [`can_link`]: the CAN FD transport under that link (ADR 0005), over
//!   a small frame-driver trait: an MCP2518FD on the G070 build, the
//!   G0B1's own FDCAN, or a fake on the host.
//! - [`plane`]: [`Plane`] itself, which is all of the above as one state
//!   machine.
//!
//! The firmware glue is thin by design:
//!
//! ```ignore
//! let mut plane = Plane::new(Setup { address, serial, .. });
//! plane.boot(now_ms(), &mut devices, reset_cause);
//! loop {
//!     plane.tick(now_ms(), &mut devices);          // bus task, 20 Hz
//!     int_out.set_level(plane.event_pending());
//!     if plane.may_feed_watchdog() { iwdg.pet(); }
//!     if plane.reset_requested() { SCB::sys_reset(); }
//! }
//! // link task:
//! if let Some(answer) = plane.handle_frame(&request, &mut out) { i2c.respond(answer) }
//! ```
//!
//! The crate is `no_std`, allocates nothing, contains no `unsafe` and no
//! floating point: it builds for `thumbv6m-none-eabi`, which has neither
//! an FPU nor compare-and-swap. The `sim` feature adds the simulated
//! devices of [`sim`] and is the only thing here that may use `std`.

#![no_std]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

#[cfg(test)]
extern crate std;

// The simulated devices keep growable buffers (a DFU image, the list of
// PC6 toggles); nothing outside the `sim` feature allocates.
#[cfg(feature = "sim")]
extern crate alloc;

pub mod backup;
pub mod can_link;
pub mod config;
pub mod crc32;
pub mod device;
pub mod discovery;
pub mod drivers;
pub mod events;
pub mod expander_watch;
pub mod id_guard;
pub mod link;
pub mod log;
pub mod model;
pub mod outputs;
pub mod plane;
pub mod poll;
pub mod power_up_clear;
pub mod sequencer;
pub mod switch_on_blank;
pub mod unit_latch;
pub mod unit_link;
pub mod update;

#[cfg(feature = "sim")]
pub mod sim;

pub use backup::{BackupSet, Intended};
pub use config::PlaneConfig;
pub use device::{
    BackupRegs, ConfigStore, CorePins, DevResult, DeviceError, DeviceSet, Devices, SegmentBus,
    UpdateStore,
};
pub use id_guard::{IdVerdict, SlotId};
pub use model::{SlotModel, UnitModel};
pub use plane::{LedPattern, Plane, Setup, reset_cause};
pub use power_up_clear::PowerUpClear;
pub use sequencer::Button;
pub use switch_on_blank::SwitchOnBlank;
pub use unit_latch::UnitLatch;
pub use unit_link::UnitLink;
