//! The firmware update over the link (ADR 0002 decision 9, ADR 0003 FW
//! records 0x90-0x94).
//!
//! FW begin erases the DFU slot, FW data records fill it, FW commit
//! checks the CRC-32 over what was written and marks the swap, a CTRL
//! reboot performs it, and FW confirm ends the new image's probation.
//! STATUS 0x18 carries the state and the offset the plane expects next,
//! which is how the controller paces itself without a long clock
//! stretch.
//!
//! The probation ladder is the controller's own (firmware ADR 0001): the
//! new image runs unconfirmed, and without a confirm inside
//! [`crate::plane::PROBATION_MS`] the plane asks for a reset and lets the
//! bootloader swap back.
//!
//! Two things are going on, and they are two enums: what is known about
//! the image that runs ([`Running`]) and where the image that comes in
//! stands ([`Transfer`]). The one place they meet is that nothing is
//! received on probation: the DFU slot then holds the image a rollback
//! needs.
//!
//! ```text
//! Confirmed    RolledBack            Probation{until_ms}
//!     ^____________|__confirm____________|  (time up: ask for a reset)
//!
//! Idle --begin--> Receiving --commit--> Ready --reboot--> the new image
//!   ^                 | any error         |
//!   |                 v                   |
//!   |<---abort--- Failed                  |
//!   |<---abort, the swap taken back ------|
//! ```

use granite_proto::{Fw, FwBegin, FwData, ImageState, UpdateProgress, UpdateState};

use crate::device::UpdateStore;

/// What is known about the running image (INFO 0x0A).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Running {
    /// It is good.
    Confirmed,
    /// The first boot after a swap: without a confirm before `until_ms`
    /// the plane asks for a reset.
    Probation {
        /// When it runs out \[ms since boot\].
        until_ms: u64,
    },
    /// The bootloader put this one back.
    RolledBack,
}

/// Where the image in flight stands (STATUS 0x18).
///
/// Erasing and verifying happen inside the call that asks for them, so
/// states 1 and 3 of the wire are never seen from this plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    /// None.
    Idle,
    /// FW data fills the DFU slot.
    Receiving {
        /// The size FW begin promised.
        size: u32,
        /// The CRC-32 FW begin promised.
        crc32: u32,
        /// The offset expected next.
        next_offset: u32,
    },
    /// Verified, and the swap is marked: the next boot runs it.
    Ready {
        /// Its size.
        size: u32,
        /// Its CRC-32.
        crc32: u32,
    },
    /// The last one failed.
    Failed {
        /// How far it had come.
        next_offset: u32,
    },
}

/// The firmware update state machine.
#[derive(Debug, Clone, Copy)]
pub struct Update {
    running: Running,
    transfer: Transfer,
}

impl Default for Update {
    fn default() -> Self {
        Update::new()
    }
}

impl Update {
    /// A confirmed image and nothing in flight.
    pub const fn new() -> Self {
        Update {
            running: Running::Confirmed,
            transfer: Transfer::Idle,
        }
    }

    /// What STATUS 0x18 reports.
    pub const fn progress(&self) -> UpdateProgress {
        let next_offset = match self.transfer {
            Transfer::Idle => 0,
            Transfer::Receiving { next_offset, .. } | Transfer::Failed { next_offset } => {
                next_offset
            }
            Transfer::Ready { size, .. } => size,
        };
        UpdateProgress::new(self.state(), next_offset)
    }

    /// The state alone.
    pub const fn state(&self) -> UpdateState {
        match self.transfer {
            Transfer::Idle => UpdateState::Idle,
            Transfer::Receiving { .. } => UpdateState::Receiving,
            Transfer::Ready { .. } => UpdateState::Ready,
            Transfer::Failed { .. } => UpdateState::Failed,
        }
    }

    /// True while a transfer is going on (STATUS 0x13, and the fast LED
    /// blink).
    pub const fn in_progress(&self) -> bool {
        matches!(
            self.transfer,
            Transfer::Receiving { .. } | Transfer::Ready { .. }
        )
    }

    /// True while the running image is unconfirmed.
    pub const fn unconfirmed(&self) -> bool {
        matches!(self.running, Running::Probation { .. })
    }

    /// True when the bootloader rolled back.
    pub const fn rolled_back(&self) -> bool {
        matches!(self.running, Running::RolledBack)
    }

    /// The image state of INFO 0x0A.
    pub const fn image_state(&self) -> ImageState {
        match self.running {
            Running::Confirmed => ImageState::Confirmed,
            Running::Probation { .. } => ImageState::Probation,
            Running::RolledBack => ImageState::RolledBack,
        }
    }

    /// Read the store at boot and start the probation clock.
    pub fn boot<U: UpdateStore>(&mut self, now_ms: u64, store: &U) {
        self.running = if store.rolled_back() {
            Running::RolledBack
        } else if store.image_unconfirmed() {
            Running::Probation {
                until_ms: now_ms + crate::plane::PROBATION_MS,
            }
        } else {
            Running::Confirmed
        };
    }

    /// Execute one FW record. False is a record that was refused or that
    /// failed; [`Update::state`] says which.
    pub fn step<U: UpdateStore>(&mut self, store: &mut U, record: Fw<'_>) -> bool {
        let (next, ok) = match (record, self.transfer) {
            // The slot holds the image to go back to.
            (Fw::Begin(_), _) if self.unconfirmed() => (Transfer::Failed { next_offset: 0 }, false),
            // A marked swap is taken back before anything touches the
            // image it points at, and one that cannot be stays what the
            // next boot does.
            (Fw::Begin(_) | Fw::Abort, ready @ Transfer::Ready { .. })
                if store.unmark_swap().is_err() =>
            {
                (ready, false)
            }
            (Fw::Begin(begin), _) => receive(store, begin),
            (Fw::Abort, _) => (Transfer::Idle, true),

            (Fw::Data(data), at @ Transfer::Receiving { .. }) => write(store, at, data),
            (Fw::Data(_), at) => (at, false),

            (Fw::Commit { crc32 }, at @ Transfer::Receiving { .. }) => verify(store, at, crc32),
            // The same commit again, after an answer that got lost.
            (Fw::Commit { crc32 }, at @ Transfer::Ready { crc32: ready, .. }) => {
                (at, crc32 == ready)
            }
            (Fw::Commit { .. }, _) => (
                Transfer::Failed {
                    next_offset: self.progress().next_offset,
                },
                false,
            ),

            (Fw::Confirm, at) => {
                // Marking the image booted would undo a marked swap; an
                // image is only ever ready on one that is confirmed.
                let ok = matches!(at, Transfer::Ready { .. }) || store.mark_booted().is_ok();
                if ok {
                    self.running = Running::Confirmed;
                }
                (at, ok)
            }
        };
        self.transfer = next;
        ok
    }

    /// Housekeeping: a probation nobody confirmed asks for a reset, and
    /// the bootloader swaps back to the image that worked.
    pub fn tick(&self, now_ms: u64, reset_request: &mut bool) {
        if matches!(self.running, Running::Probation { until_ms } if now_ms >= until_ms) {
            *reset_request = true;
        }
    }
}

/// FW 0x90 begin: erase the DFU slot.
fn receive<U: UpdateStore>(store: &mut U, begin: FwBegin) -> (Transfer, bool) {
    if begin.size == 0 || begin.size > store.dfu_capacity() || store.erase_dfu().is_err() {
        return (Transfer::Failed { next_offset: 0 }, false);
    }
    (
        Transfer::Receiving {
            size: begin.size,
            crc32: begin.crc32,
            next_offset: 0,
        },
        true,
    )
}

/// FW 0x91 data.
///
/// A record the plane already has (an offset below what it expects) is a
/// retransmission and is accepted without writing again; one past what
/// it expects would leave a hole and is refused, leaving the offset in
/// STATUS for the controller to go back to.
fn write<U: UpdateStore>(store: &mut U, at: Transfer, data: FwData<'_>) -> (Transfer, bool) {
    let Transfer::Receiving {
        size,
        crc32,
        next_offset,
    } = at
    else {
        return (at, false);
    };
    if data.offset < next_offset {
        return (at, true);
    }
    if data.offset > next_offset || data.next_offset() > size {
        return (at, false);
    }
    if store.write_dfu(data.offset, data.data).is_err() {
        return (Transfer::Failed { next_offset }, false);
    }
    (
        Transfer::Receiving {
            size,
            crc32,
            next_offset: data.next_offset(),
        },
        true,
    )
}

/// FW 0x92 commit: check the CRC over the DFU slot and mark the swap.
fn verify<U: UpdateStore>(store: &mut U, at: Transfer, crc: u32) -> (Transfer, bool) {
    let Transfer::Receiving {
        size,
        crc32,
        next_offset,
    } = at
    else {
        return (at, false);
    };
    let good = next_offset == size
        && crc == crc32
        && store.crc32_dfu(size) == Ok(crc32)
        && store.mark_swap().is_ok();
    if good {
        (Transfer::Ready { size, crc32 }, true)
    } else {
        (Transfer::Failed { next_offset }, false)
    }
}
