//! Where the plane stands with the unit board on one mux channel: one
//! enum and one transition function (firmware/docs/state-machine-audit.md
//! P1).
//!
//! ```text
//! Absent/Lost/Stuck --Found--> Configuring --Configured--> Ready
//!                                  |  ^                    |   |
//!                               Nak x2 |             ConfigLost Nak
//!                                  v  +--------------------+   v
//!                          Lost (or Absent) <-- Nak ------- Suspect
//!
//! Configuring/Relapsed --Relapsed--> Relapsed --Configured--> Ready
//! ```
//!
//! Only a unit in [`UnitLink::Ready`] is polled, or one in
//! [`UnitLink::Suspect`] whose configuration was just read back right. A
//! repair is therefore never followed by a look at the unit's lines in the same cycle: what
//! was read before it says nothing any more, and what a part that was
//! just configured holds in RAM is not a sample.
//!
//! The function here is pure. Reading the part, configuring it and
//! telling the controller are [`crate::discovery`],
//! [`crate::expander_watch`] and [`crate::poll`].

use crate::discovery::{LOST_AFTER_NAKS, RESCAN_MS};
use crate::expander_watch::EXP_CHECK_MS;
use crate::model::POLL_PERIOD_MS;

/// The longest wait between two repairs of a part that keeps losing its
/// configuration \[ms\].
///
/// Half of [`EXP_CHECK_MS`]: that and the PGD-driven read-back are the
/// two reads a second such a part got before it had a state of its own,
/// and a repair must not come later than it did then.
pub const RELAPSE_MAX_MS: u64 = EXP_CHECK_MS / 2;

/// Repairs in a row that did not hold after which the unit's last
/// samples are too old to keep reporting (under a second).
pub const RELAPSES_TO_FORGET: u8 = 5;

/// Where the plane stands with one unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitLink {
    /// Nothing ever answered here.
    Absent {
        /// When the channel is probed again.
        next_ms: u64,
    },
    /// The part answers and has to be given its configuration, on the
    /// next poll cycle at the latest.
    Configuring {
        /// Attempts in a row that failed.
        naks: u8,
        /// The unit was in use before, so failing makes it lost and not
        /// absent.
        known: bool,
    },
    /// Configured and polled.
    Ready {
        /// When the configuration is read back again.
        check_ms: u64,
    },
    /// Something on the unit did not answer. The configuration is read
    /// back before anything else is believed.
    Suspect {
        /// Errors in a row.
        naks: u8,
    },
    /// The part lost its configuration again right after it was given.
    Relapsed {
        /// Repairs in a row that did not hold.
        tries: u8,
        /// Attempts in a row that were not even acknowledged.
        naks: u8,
        /// When the next repair is due.
        next_ms: u64,
    },
    /// A unit answered and stopped.
    Lost {
        /// When the channel is probed again.
        next_ms: u64,
    },
    /// The segment is stuck; skipped until the next re-scan.
    Stuck {
        /// When the channel is probed again.
        next_ms: u64,
    },
}

/// What happened to a unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkEvent {
    /// A probe found an expander.
    Found,
    /// The part took its configuration and still had it afterwards.
    Configured,
    /// The part took its configuration and had lost it again when the
    /// plane looked.
    Relapsed,
    /// A whole poll cycle answered.
    Polled,
    /// The configuration read back right.
    ConfigGood,
    /// The configuration read back wrong, twice.
    ConfigLost,
    /// Something on the unit did not answer.
    Nak,
    /// The segment is stuck.
    Stuck,
}

impl UnitLink {
    /// A channel nothing has answered on yet, to be probed at once.
    pub const fn new() -> Self {
        UnitLink::Absent { next_ms: 0 }
    }

    /// The one transition function. An event that means nothing in a
    /// state leaves it alone.
    pub const fn step(self, now_ms: u64, event: LinkEvent) -> Self {
        use LinkEvent as E;
        use UnitLink as L;
        let rescan = now_ms + RESCAN_MS;
        // A part that acknowledged and then took no configuration may
        // have a slot on that is meant to be off: it is probed again on
        // the next cycle, and only a silent probe puts it on the slow
        // re-scan.
        let soon = now_ms + POLL_PERIOD_MS as u64;
        let ready = L::Ready {
            check_ms: now_ms + EXP_CHECK_MS,
        };
        match (self, event) {
            (_, E::Stuck) => L::Stuck { next_ms: rescan },

            (L::Absent { .. }, E::Found) => L::Configuring {
                naks: 0,
                known: false,
            },
            (L::Lost { .. } | L::Stuck { .. }, E::Found) => L::Configuring {
                naks: 0,
                known: true,
            },
            // A probe nobody answered: the same state, later.
            (L::Absent { .. }, E::Nak) => L::Absent { next_ms: rescan },
            (L::Lost { .. }, E::Nak) => L::Lost { next_ms: rescan },
            (L::Stuck { .. }, E::Nak) => L::Stuck { next_ms: rescan },

            (L::Configuring { .. } | L::Relapsed { .. }, E::Configured) => ready,
            (L::Configuring { .. }, E::Relapsed) => L::Relapsed {
                tries: 1,
                naks: 0,
                next_ms: now_ms + relapse_wait_ms(1),
            },
            (L::Relapsed { tries, .. }, E::Relapsed) => {
                let tries = tries.saturating_add(1);
                L::Relapsed {
                    tries,
                    naks: 0,
                    next_ms: now_ms + relapse_wait_ms(tries),
                }
            }
            (L::Configuring { naks, known }, E::Nak) => {
                if naks + 1 < LOST_AFTER_NAKS {
                    L::Configuring {
                        naks: naks + 1,
                        known,
                    }
                } else if known {
                    L::Lost { next_ms: soon }
                } else {
                    L::Absent { next_ms: soon }
                }
            }
            (L::Relapsed { tries, naks, .. }, E::Nak) => {
                if naks + 1 < LOST_AFTER_NAKS {
                    L::Relapsed {
                        tries,
                        naks: naks + 1,
                        next_ms: now_ms,
                    }
                } else {
                    L::Lost { next_ms: soon }
                }
            }

            (L::Ready { .. }, E::ConfigGood) => ready,
            (L::Suspect { .. }, E::Polled) => ready,
            (L::Ready { .. } | L::Suspect { .. }, E::ConfigLost) => L::Configuring {
                naks: 0,
                known: true,
            },
            (L::Ready { .. }, E::Nak) => L::Suspect { naks: 1 },
            (L::Suspect { naks }, E::Nak) => {
                if naks + 1 < LOST_AFTER_NAKS {
                    L::Suspect { naks: naks + 1 }
                } else {
                    L::Lost { next_ms: rescan }
                }
            }

            (state, _) => state,
        }
    }

    /// True while the channel is on the re-scan rather than the poll.
    pub const fn scanning(&self) -> bool {
        matches!(
            self,
            UnitLink::Absent { .. } | UnitLink::Lost { .. } | UnitLink::Stuck { .. }
        )
    }

    /// Whether the re-scan may probe this channel now.
    pub const fn scan_due(&self, now_ms: u64) -> bool {
        match self {
            UnitLink::Absent { next_ms }
            | UnitLink::Lost { next_ms }
            | UnitLink::Stuck { next_ms } => now_ms >= *next_ms,
            _ => false,
        }
    }

    /// Whether the part is to be configured now.
    pub const fn configure_due(&self, now_ms: u64) -> bool {
        match self {
            UnitLink::Configuring { .. } => true,
            UnitLink::Relapsed { next_ms, .. } => now_ms >= *next_ms,
            _ => false,
        }
    }

    /// Whether the configuration is to be read back before the part is
    /// polled.
    pub const fn check_due(&self, now_ms: u64) -> bool {
        match self {
            UnitLink::Ready { check_ms } => now_ms >= *check_ms,
            UnitLink::Suspect { .. } => true,
            _ => false,
        }
    }

    /// Whether the part holds its configuration as far as the plane
    /// knows, so an output written to it is an output. A single error
    /// ([`UnitLink::Suspect`]) does not stop a command.
    pub const fn writable(&self) -> bool {
        matches!(self, UnitLink::Ready { .. } | UnitLink::Suspect { .. })
    }
}

impl Default for UnitLink {
    fn default() -> Self {
        UnitLink::new()
    }
}

/// How long to wait before repair number `tries + 1` \[ms\]: the next
/// poll cycle first, then twice as long each time, up to
/// [`RELAPSE_MAX_MS`].
const fn relapse_wait_ms(tries: u8) -> u64 {
    let doublings = if tries > 8 { 7 } else { tries.saturating_sub(1) };
    let wait = (POLL_PERIOD_MS as u64) << doublings;
    if wait > RELAPSE_MAX_MS {
        RELAPSE_MAX_MS
    } else {
        wait
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use LinkEvent as E;
    use UnitLink as L;

    fn run(from: L, now_ms: u64, events: &[E]) -> L {
        events.iter().fold(from, |s, e| s.step(now_ms, *e))
    }

    #[test]
    fn a_unit_is_polled_only_once_it_holds_its_configuration() {
        let s = run(L::new(), 0, &[E::Found]);
        assert!(!s.writable() && s.configure_due(0));
        let s = s.step(0, E::Configured);
        assert_eq!(s, L::Ready { check_ms: EXP_CHECK_MS });
        assert!(!s.check_due(EXP_CHECK_MS - 1) && s.check_due(EXP_CHECK_MS));
        assert_eq!(
            s.step(10, E::ConfigLost),
            L::Configuring { naks: 0, known: true }
        );
    }

    #[test]
    fn two_errors_in_a_row_lose_a_unit_whatever_it_was_doing() {
        let ready = run(L::new(), 0, &[E::Found, E::Configured]);
        assert_eq!(ready.step(0, E::Nak), L::Suspect { naks: 1 });
        let lost = L::Lost { next_ms: RESCAN_MS };
        assert_eq!(run(ready, 0, &[E::Nak, E::Nak]), lost);
        // One that did acknowledge before is probed again at once.
        let soon = L::Lost {
            next_ms: POLL_PERIOD_MS as u64,
        };
        assert_eq!(run(ready, 0, &[E::ConfigLost, E::Nak, E::Nak]), soon);
        assert_eq!(
            run(ready, 0, &[E::ConfigLost, E::Relapsed, E::Nak, E::Nak]),
            soon
        );
        assert_eq!(soon.step(50, E::Nak), L::Lost { next_ms: 50 + RESCAN_MS });
        // A cycle that answered in between starts the count again.
        assert_eq!(
            run(ready, 0, &[E::Nak, E::Polled, E::Nak]),
            L::Suspect { naks: 1 }
        );
        // The configuration alone does not: a monitor may be the one
        // that is silent.
        assert_eq!(run(ready, 0, &[E::Nak, E::ConfigGood, E::Nak]), lost);
    }

    #[test]
    fn a_newcomer_that_cannot_be_configured_was_never_there() {
        assert_eq!(
            run(L::new(), 0, &[E::Found, E::Nak, E::Nak]),
            L::Absent {
                next_ms: POLL_PERIOD_MS as u64
            }
        );
    }

    #[test]
    fn a_relapse_is_retried_on_the_next_cycle_and_then_backs_off() {
        let mut s = L::Configuring { naks: 0, known: true };
        let mut waits = [0u64; 8];
        for wait in waits.iter_mut() {
            s = s.step(1_000, E::Relapsed);
            let L::Relapsed { next_ms, .. } = s else {
                panic!("{s:?}");
            };
            *wait = next_ms - 1_000;
            assert!(!s.writable());
        }
        assert_eq!(waits, [50, 100, 200, 400, 500, 500, 500, 500]);
        for _ in 0..300 {
            s = s.step(1_000, E::Relapsed);
        }
        assert!(s.configure_due(1_000 + RELAPSE_MAX_MS));
        assert!(matches!(s.step(0, E::Configured), L::Ready { .. }));
    }

    #[test]
    fn a_stuck_segment_waits_for_the_rescan() {
        let ready = run(L::new(), 0, &[E::Found, E::Configured]);
        let stuck = ready.step(100, E::Stuck);
        assert!(stuck.scanning() && !stuck.scan_due(100));
        assert!(stuck.scan_due(100 + RESCAN_MS));
        // Late news from the cycle it happened in changes nothing.
        assert_eq!(stuck.step(100, E::Polled), stuck);
        assert_eq!(stuck.step(100, E::Configured), stuck);
    }
}
