//! The confirm window of a block switch (ADR 0006 component 18).
//!
//! A switch has two configurations: the one it runs and the one in its
//! flash. A staged change goes into the first only, so the flash always
//! holds the last confirmed one.
//!
//! ```text
//!          Staged                 Confirmed            Saved(true)
//! Clean -----------> Unconfirmed -----------> SaveOwed ----------> Clean
//!                    |    ^  |                   | | ^
//!                    |    +--+ Staged            | +-+ Saved(false), tried
//!                    |                    Staged |     again
//!                    | Revert                    v
//!                    v                        Waiting --Saved(true)--> Unconfirmed
//!                 Reverting --Undone(true)--> Clean
//! ```
//!
//! What a revert goes back to is what the switch read as before the
//! *first* write of the window. A second change staged on top adds to
//! what has to be undone and leaves that baseline alone.
//!
//! [`Window::may_save`] and [`Window::may_enforce`] are the invariant:
//! nothing that is not confirmed gets into the switch's flash.

use alloc::boxed::Box;
use alloc::format;
use alloc::vec::Vec;

use super::model::{DesiredStorm, SwitchDesired, SwitchState, same_mac};

/// How long after a failed save the next one is tried \[ms\].
pub const SAVE_RETRY_MS: u64 = 60_000;

/// How long after a failed revert the next one is tried \[ms\].
pub const UNDO_RETRY_MS: u64 = 10_000;

/// What takes an unconfirmed change back.
#[derive(Debug, Clone, PartialEq)]
pub struct Undo {
    /// The switch as it read before the first write.
    pub baseline: Box<SwitchState>,
    /// Every key any change of this window wrote. Only which keys are
    /// there matters, not their values ([`super::plan::undo_desired`]).
    pub touched: SwitchDesired,
}

/// Where the confirm window is.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Window {
    /// Nothing is staged, and what was confirmed is saved.
    #[default]
    Clean,
    /// The section is staged.
    Unconfirmed {
        /// How to take it back; `None` while nothing was written.
        undo: Option<Undo>,
    },
    /// Confirmed, and not in the switch's flash yet: the save failed or
    /// is about to be made.
    SaveOwed {
        /// When to try (again) \[ms\].
        retry_at_ms: u64,
    },
    /// A change was staged while a save was owed. Nothing of it is
    /// written before that save, or the flash could never hold the
    /// change that was confirmed.
    Waiting {
        /// When to try to save again \[ms\].
        retry_at_ms: u64,
    },
    /// The change has to go, and has not gone yet.
    Reverting {
        /// How to take it back.
        undo: Undo,
        /// When to try (again) \[ms\].
        retry_at_ms: u64,
    },
}

/// What can happen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WindowEvent<'a> {
    /// The section was staged (again).
    Staged,
    /// The staged section was confirmed.
    Confirmed,
    /// The staged section was given up, or its time ran out.
    Revert,
    /// Ops towards `desired` are about to be written to a switch that
    /// reads as `state`.
    Write {
        /// The state the ops were planned from.
        state: &'a SwitchState,
        /// The desired state they were planned towards.
        desired: &'a SwitchDesired,
    },
    /// The confirmed desired state was put back after a drift.
    Enforced,
    /// The answer to [`WindowAction::Save`], and to a save the operator
    /// asked for.
    Saved(bool),
    /// The answer to [`WindowAction::Undo`]: the switch is back on the
    /// baseline, or neither the undo nor a reboot worked.
    Undone(bool),
    /// The switch rebooted (or was reset): it runs what its flash holds.
    Rebooted,
    /// `info.cgi` was read from the unit with this MAC.
    Unit(&'a str),
    /// The switch answers and time passed.
    Tick,
}

/// What the worker has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowAction {
    /// Read, plan and apply the desired state, without saving.
    Apply,
    /// Save to flash; answer [`WindowEvent::Saved`].
    Save,
    /// Take the change back; answer [`WindowEvent::Undone`].
    Undo,
}

impl Window {
    /// True when a save writes nothing unconfirmed to flash.
    pub const fn may_save(&self) -> bool {
        !matches!(
            self,
            Window::Unconfirmed { undo: Some(_) } | Window::Reverting { .. }
        )
    }

    /// True when the desired state may be put back *and saved* on its
    /// own: only while nothing is staged.
    pub const fn may_enforce(&self) -> bool {
        matches!(self, Window::Clean)
    }

    /// True when the desired state may be applied at all.
    pub const fn may_apply(&self) -> bool {
        !matches!(self, Window::Waiting { .. } | Window::Reverting { .. })
    }

    /// How to take the change back, while there is one.
    pub const fn undo(&self) -> Option<&Undo> {
        match self {
            Window::Unconfirmed { undo } => undo.as_ref(),
            Window::Reverting { undo, .. } => Some(undo),
            _ => None,
        }
    }
}

/// One step.
pub fn step(
    state: Window,
    event: WindowEvent<'_>,
    now_ms: u64,
) -> (Window, Option<WindowAction>) {
    use WindowAction::{Apply, Save, Undo as TakeBack};
    match (state, event) {
        // -- staged ----------------------------------------------------
        (Window::Clean, WindowEvent::Staged) => (Window::Unconfirmed { undo: None }, Some(Apply)),
        (state @ Window::Unconfirmed { .. }, WindowEvent::Staged) => (state, Some(Apply)),
        (Window::SaveOwed { .. } | Window::Waiting { .. }, WindowEvent::Staged) => (
            Window::Waiting {
                retry_at_ms: now_ms + SAVE_RETRY_MS,
            },
            Some(Save),
        ),
        // The old change has not gone and the new one goes on top: the
        // baseline is still the last confirmed state.
        (Window::Reverting { undo, .. }, WindowEvent::Staged) => {
            (Window::Unconfirmed { undo: Some(undo) }, Some(Apply))
        }

        // -- written ---------------------------------------------------
        (Window::Unconfirmed { undo }, WindowEvent::Write { state, desired }) => {
            let undo = Some(match undo {
                Some(mut undo) => {
                    undo.add(state, desired);
                    undo
                }
                None => Undo::new(state, desired),
            });
            (Window::Unconfirmed { undo }, None)
        }
        (Window::Clean, WindowEvent::Enforced) => (
            Window::SaveOwed {
                retry_at_ms: now_ms + SAVE_RETRY_MS,
            },
            Some(Save),
        ),

        // -- confirmed -------------------------------------------------
        (Window::Unconfirmed { undo: Some(_) }, WindowEvent::Confirmed) => (
            Window::SaveOwed {
                retry_at_ms: now_ms + SAVE_RETRY_MS,
            },
            Some(Save),
        ),
        (Window::Unconfirmed { undo: None }, WindowEvent::Confirmed | WindowEvent::Revert) => {
            (Window::Clean, None)
        }
        (Window::Waiting { retry_at_ms }, WindowEvent::Confirmed | WindowEvent::Revert) => {
            (Window::SaveOwed { retry_at_ms }, None)
        }

        // -- saved -----------------------------------------------------
        (Window::SaveOwed { .. }, WindowEvent::Saved(true)) => (Window::Clean, None),
        (Window::SaveOwed { .. }, WindowEvent::Saved(false)) => (
            Window::SaveOwed {
                retry_at_ms: now_ms + SAVE_RETRY_MS,
            },
            None,
        ),
        (Window::Waiting { .. }, WindowEvent::Saved(true)) => {
            (Window::Unconfirmed { undo: None }, Some(Apply))
        }
        (Window::Waiting { .. }, WindowEvent::Saved(false)) => (
            Window::Waiting {
                retry_at_ms: now_ms + SAVE_RETRY_MS,
            },
            None,
        ),

        // -- reverted --------------------------------------------------
        (Window::Unconfirmed { undo: Some(undo) }, WindowEvent::Revert) => (
            Window::Reverting {
                undo,
                retry_at_ms: now_ms + UNDO_RETRY_MS,
            },
            Some(TakeBack),
        ),
        (Window::Reverting { .. }, WindowEvent::Undone(true)) => (Window::Clean, None),
        (Window::Reverting { undo, .. }, WindowEvent::Undone(false)) => (
            Window::Reverting {
                undo,
                retry_at_ms: now_ms + UNDO_RETRY_MS,
            },
            None,
        ),

        // -- the switch went back to its flash -------------------------
        (Window::Unconfirmed { .. }, WindowEvent::Rebooted) => {
            (Window::Unconfirmed { undo: None }, None)
        }
        (Window::SaveOwed { .. } | Window::Reverting { .. }, WindowEvent::Rebooted) => {
            (Window::Clean, None)
        }

        // -- another unit at this address ------------------------------
        (Window::Unconfirmed { undo: Some(undo) }, WindowEvent::Unit(mac))
            if !undo.is_of(mac) =>
        {
            (Window::Unconfirmed { undo: None }, None)
        }
        (Window::Reverting { undo, .. }, WindowEvent::Unit(mac)) if !undo.is_of(mac) => {
            (Window::Clean, None)
        }

        // -- time ------------------------------------------------------
        (Window::SaveOwed { retry_at_ms }, WindowEvent::Tick) if now_ms >= retry_at_ms => (
            Window::SaveOwed {
                retry_at_ms: now_ms + SAVE_RETRY_MS,
            },
            Some(Save),
        ),
        (Window::Waiting { retry_at_ms }, WindowEvent::Tick) if now_ms >= retry_at_ms => (
            Window::Waiting {
                retry_at_ms: now_ms + SAVE_RETRY_MS,
            },
            Some(Save),
        ),
        (Window::Reverting { undo, retry_at_ms }, WindowEvent::Tick) if now_ms >= retry_at_ms => (
            Window::Reverting {
                undo,
                retry_at_ms: now_ms + UNDO_RETRY_MS,
            },
            Some(TakeBack),
        ),

        // Everything else changes nothing: a write with nothing staged,
        // a confirm with nothing staged, a save the operator asked for.
        (state, _) => (state, None),
    }
}

impl Undo {
    fn new(state: &SwitchState, desired: &SwitchDesired) -> Self {
        let mut baseline = Box::new(state.clone());
        // Not configuration, so not something to go back to, and the
        // MAC table is the largest part of the state.
        baseline.macs = Vec::new();
        baseline.stats = Vec::new();
        Undo {
            baseline,
            touched: desired.clone(),
        }
    }

    /// Another change of the same window.
    fn add(&mut self, state: &SwitchState, desired: &SwitchDesired) {
        // The storm page is only read when a desired state mentions it.
        // Nothing of this window has written to it before now, so what
        // it reads as is still the confirmed state.
        if self.touched.storm.is_none() && self.baseline.storm.is_empty() {
            self.baseline.storm = state.storm.clone();
        }
        touch(&mut self.touched, desired);
    }

    /// True when the baseline was read from the unit with this MAC, or
    /// when there is no telling.
    fn is_of(&self, mac: &str) -> bool {
        self.baseline
            .info
            .as_ref()
            .is_none_or(|info| info.mac.is_empty() || same_mac(&info.mac, mac))
    }
}

/// Add the keys of `more` to the keys of `all`.
fn touch(all: &mut SwitchDesired, more: &SwitchDesired) {
    all.vlans = all.vlans.take().or_else(|| more.vlans.clone());
    for port in &more.ports {
        match all.ports.iter_mut().find(|p| p.port == port.port) {
            Some(have) => {
                have.mode = have.mode.or(port.mode);
                have.enabled = have.enabled.or(port.enabled);
                have.speed = have.speed.or(port.speed);
            }
            None => all.ports.push(port.clone()),
        }
    }
    all.jumbo = all.jumbo.or(more.jumbo);
    all.storm = match (all.storm.take(), &more.storm) {
        (Some(have), Some(more)) => Some(DesiredStorm {
            ports: format!("{},{}", have.ports, more.ports),
            ..have
        }),
        (have, more) => have.or_else(|| more.clone()),
    };
    all.loop_mode = all.loop_mode.or(more.loop_mode);
    all.ip = all.ip.take().or_else(|| more.ip.clone());
}
