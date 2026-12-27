//! Commit-confirm of a configuration change (ADR 0001 component 6), as a
//! state machine the firmware and the simulator share.
//!
//! Each section that can cut the session has its own stage, and all of
//! them share one deadline:
//!
//! ```text
//!             Staged              Confirm
//! (stored) ----------> Staged{gen} ------> Promoting{gen} --> (stored)
//!     ^                  |  ^                 |   flash written
//!     |           Revert |  +-----------------+
//!     |         deadline v       not written
//!     +----------- Restoring{why}
//!       live value
//!       back
//! ```
//!
//! - A section is confirmed when its flash write is reported, not when the
//!   operator asks. A write that failed leaves it staged, and the deadline
//!   still counts.
//! - Staging gets a generation number, so an answer about an earlier value
//!   (a broker session, a flash write, a restore) cannot settle a later one.
//! - Staging a section again cancels a restore that is still queued.
//!
//! The deadline here is the only one. Whoever ticks does the revert; a
//! second watcher asks [`ConfirmBook::net_overdue`].

use alloc::vec::Vec;

use crate::config::{NetCfg, Section};

/// The window when nothing says otherwise \[s\].
pub const DEFAULT_WINDOW_S: u32 = 300;

/// How long after the deadline the second watcher gives up on the first
/// one and reverts by itself \[ms\].
pub const OVERDUE_MS: u64 = 5_000;

/// Why a section goes back to its stored value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// The window ran out.
    Timeout,
    /// Someone asked.
    Asked,
}

impl Why {
    /// The `reverted` event's detail.
    pub const fn as_str(self) -> &'static str {
        match self {
            Why::Timeout => "not confirmed in time",
            Why::Asked => "reverted on request",
        }
    }
}

/// Where one section is. A section the book does not hold runs on its
/// stored value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Live, and waiting for a confirm.
    Staged {
        /// Which staging this is.
        generation: u32,
    },
    /// Confirmed; the flash write is on its way.
    Promoting {
        /// Which staging this is.
        generation: u32,
    },
    /// Given up; the stored value is not live yet.
    Restoring {
        /// Why.
        why: Why,
    },
}

/// What can happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmEvent {
    /// A new value is in the staging slot. It restarts the one window, so
    /// a second change is not handed a deadline that is about to pass.
    Staged {
        /// Which section.
        section: Section,
        /// The window \[s\]; 0 is [`DEFAULT_WINDOW_S`].
        window_s: u32,
    },
    /// The operator confirmed everything.
    Confirm,
    /// This staging of this section proved itself.
    ConfirmOne {
        /// Which section.
        section: Section,
        /// The generation that did.
        generation: u32,
    },
    /// What became of a [`ConfirmAction::Promote`].
    Stored {
        /// Which section.
        section: Section,
        /// The generation it was about.
        generation: u32,
        /// It is in the flash.
        ok: bool,
    },
    /// The operator wants everything back.
    Revert,
    /// Time passes.
    Tick,
    /// The stored value of this section is live again.
    Restored {
        /// Which section.
        section: Section,
    },
}

/// What the platform has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmAction {
    /// Move the staging slot into the stored configuration, then report
    /// [`ConfirmEvent::Stored`].
    Promote {
        /// Which section.
        section: Section,
        /// To be handed back.
        generation: u32,
    },
    /// Drop the staging slot, and take back what the section changed
    /// elsewhere (the block switch).
    Undo {
        /// Which section.
        section: Section,
        /// Why.
        why: Why,
    },
    /// Put the stored value into the live configuration, then report
    /// [`ConfirmEvent::Restored`]. Asked for on every tick until then.
    Restore {
        /// Which section.
        section: Section,
        /// Why.
        why: Why,
    },
    /// Restart into the stored configuration: the way back for `net`,
    /// whose live interface was changed.
    Reboot,
}

/// Every section that is not on its stored value, and the deadline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfirmBook {
    entries: Vec<(Section, Stage)>,
    deadline_ms: u64,
    generation: u32,
}

impl ConfirmBook {
    /// Everything stored.
    pub const fn new() -> Self {
        ConfirmBook {
            entries: Vec::new(),
            deadline_ms: 0,
            generation: 0,
        }
    }

    /// Where `section` is; `None` for "stored".
    pub fn stage(&self, section: Section) -> Option<Stage> {
        self.entries
            .iter()
            .find(|(s, _)| *s == section)
            .map(|(_, stage)| *stage)
    }

    /// The generation of `section` while it waits for a confirm.
    pub fn generation(&self, section: Section) -> Option<u32> {
        match self.stage(section) {
            Some(Stage::Staged { generation }) => Some(generation),
            _ => None,
        }
    }

    /// Everything that waits for a confirm, in staging order.
    pub fn staged(&self) -> Vec<Section> {
        self.entries
            .iter()
            .filter(|(_, stage)| !matches!(stage, Stage::Restoring { .. }))
            .map(|(section, _)| *section)
            .collect()
    }

    /// Whole seconds left before the revert.
    pub fn seconds_left(&self, now_ms: u64) -> u32 {
        (self.deadline_ms.saturating_sub(now_ms) / 1000) as u32
    }

    /// True when `net` should have been reverted a while ago and was not:
    /// what the network thread restarts on by itself, so that a board that
    /// cut itself off comes back even if the thread that ticks is stuck.
    pub fn net_overdue(&self, now_ms: u64) -> bool {
        self.stage(Section::Net).is_some() && now_ms >= self.deadline_ms + OVERDUE_MS
    }

    fn set(&mut self, section: Section, stage: Stage) {
        match self.entries.iter_mut().find(|(s, _)| *s == section) {
            Some(entry) => entry.1 = stage,
            None => self.entries.push((section, stage)),
        }
    }

    fn remove(&mut self, section: Section) {
        self.entries.retain(|(s, _)| *s != section);
    }

    fn promote(&mut self, which: impl Fn(Section, u32) -> bool) -> Vec<ConfirmAction> {
        let mut actions = Vec::new();
        for (section, stage) in &mut self.entries {
            if let Stage::Staged { generation } = *stage
                && which(*section, generation)
            {
                *stage = Stage::Promoting { generation };
                actions.push(ConfirmAction::Promote {
                    section: *section,
                    generation,
                });
            }
        }
        actions
    }

    /// Give up everything staged. The restores themselves come with the
    /// next tick: whoever asks may hold the configuration they write to.
    fn give_up(&mut self, why: Why) -> Vec<ConfirmAction> {
        let mut actions = Vec::new();
        let mut reboot = false;
        for (section, stage) in &mut self.entries {
            if matches!(stage, Stage::Staged { .. }) {
                *stage = Stage::Restoring { why };
                reboot |= *section == Section::Net;
                actions.push(ConfirmAction::Undo {
                    section: *section,
                    why,
                });
            }
        }
        if reboot {
            actions.push(ConfirmAction::Reboot);
        }
        actions
    }

    fn owed(&self) -> Vec<ConfirmAction> {
        self.entries
            .iter()
            .filter_map(|(section, stage)| match stage {
                Stage::Restoring { .. } if *section == Section::Net => Some(ConfirmAction::Reboot),
                Stage::Restoring { why } => Some(ConfirmAction::Restore {
                    section: *section,
                    why: *why,
                }),
                _ => None,
            })
            .collect()
    }
}

/// The window a staged section asks for: `net` brings its own, so a client
/// that shortens it gets the short one for that very change.
pub fn window_s(section: Section, json: &str) -> u32 {
    let own = if section == Section::Net {
        serde_json::from_str::<NetCfg>(json).map_or(0, |net| net.t_confirm_s)
    } else {
        0
    };
    if own == 0 { DEFAULT_WINDOW_S } else { own }
}

/// One step. No actions on a `Confirm` or `Revert` means nothing was staged.
pub fn step(
    mut book: ConfirmBook,
    event: ConfirmEvent,
    now_ms: u64,
) -> (ConfirmBook, Vec<ConfirmAction>) {
    let actions = match event {
        ConfirmEvent::Staged { section, window_s } => {
            let window_s = if window_s == 0 {
                DEFAULT_WINDOW_S
            } else {
                window_s
            };
            book.generation = book.generation.wrapping_add(1);
            let generation = book.generation;
            book.set(section, Stage::Staged { generation });
            book.deadline_ms = now_ms + u64::from(window_s) * 1000;
            Vec::new()
        }
        ConfirmEvent::Confirm => book.promote(|_, _| true),
        ConfirmEvent::ConfirmOne {
            section,
            generation,
        } => book.promote(|s, g| s == section && g == generation),
        ConfirmEvent::Stored {
            section,
            generation,
            ok,
        } => {
            if book.stage(section) == Some(Stage::Promoting { generation }) {
                if ok {
                    book.remove(section);
                } else {
                    book.set(section, Stage::Staged { generation });
                }
            }
            Vec::new()
        }
        ConfirmEvent::Revert => book.give_up(Why::Asked),
        ConfirmEvent::Tick => {
            let mut actions = if now_ms >= book.deadline_ms {
                book.give_up(Why::Timeout)
            } else {
                Vec::new()
            };
            for owed in book.owed() {
                if !actions.contains(&owed) {
                    actions.push(owed);
                }
            }
            actions
        }
        ConfirmEvent::Restored { section } => {
            if matches!(book.stage(section), Some(Stage::Restoring { .. })) {
                book.remove(section);
            }
            Vec::new()
        }
    };
    (book, actions)
}
