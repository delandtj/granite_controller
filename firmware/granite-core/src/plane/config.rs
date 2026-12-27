//! The config the controller wants a plane to have.
//!
//! ADR 0004 decision 5: "config push (compare the config hash, write
//! on mismatch)". The hash is the plane's own CRC-32 over its stored
//! set (ADR 0003 CONFIG 0x80) and its layout is the plane's business,
//! so the controller cannot compute it: it learns the hash a set
//! produces by writing the set once and reading INFO back.
//!
//! So a desired config carries the records and, optionally, the hash
//! the plane reported the last time this exact set was stored. The
//! firmware may persist that hash with its own config, which saves one
//! write per plane per controller boot; without it the client pushes
//! once after it finds the plane, learns the hash, and then leaves the
//! plane alone.
//!
//! A CONFIG_W write has no sequence number and therefore no result
//! code (ADR 0003 decision 3 gives the block none): the plane applies
//! and stores the set only when it ends with the commit record, raises
//! `config stored` and shows its hash. A set it will not take it drops
//! without a word. So a push is answered by the hash moving or by the
//! event - a plane that already held the set stores it again and its
//! hash stays - and [`PUSH_TRIES`] pushes with neither inside
//! [`PUSH_SETTLE_MS`] mean the plane refused the set.

use alloc::vec::Vec;

use granite_proto::Config as ConfigRecord;

/// How often the client writes the same set before it calls the plane's
/// silence a refusal.
pub const PUSH_TRIES: u32 = 3;

/// How long a plane has to show that it stored a set \[ms\]: a flash
/// write, and the STATUS poll that says an event is waiting.
pub const PUSH_SETTLE_MS: u64 = 3_000;

/// Where a set stands on its plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Push {
    /// Not known to be there: it has to be written.
    Unknown {
        /// Pushes that were not answered.
        unanswered: u32,
    },
    /// Written, and the plane has not said anything about it yet.
    Sent {
        /// The plane's hash when it went out.
        before: u32,
        /// When it went out.
        at_ms: u64,
        /// The plane has raised `config stored` since.
        stored: bool,
        /// Pushes before this one that were not answered.
        unanswered: u32,
    },
    /// The plane stored it and reported this hash.
    Stored {
        /// The hash.
        hash: u32,
    },
    /// The client has given up on it.
    Refused,
}

/// What an INFO read says about a push.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushAnswer {
    /// Nothing was sent, or nothing is known yet.
    Nothing,
    /// The plane holds the set now.
    Stored,
    /// The last try went unanswered: the plane refused the set.
    Refused,
}

/// The config set the controller wants on one plane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredConfig {
    /// The records, without the commit record (the client appends it).
    records: Vec<ConfigRecord>,
    push: Push,
}

impl DesiredConfig {
    /// A desired set. `stored_hash` is the hash the plane is expected
    /// to report once it holds this set, if the firmware kept it from
    /// an earlier run; `None` means "push it once and find out".
    pub fn new(records: Vec<ConfigRecord>, stored_hash: Option<u32>) -> Self {
        DesiredConfig {
            records: records
                .into_iter()
                .filter(|r| !matches!(r, ConfigRecord::Commit | ConfigRecord::Hash(_)))
                .collect(),
            push: match stored_hash {
                Some(hash) => Push::Stored { hash },
                None => Push::Unknown { unanswered: 0 },
            },
        }
    }

    /// The records, without the commit.
    pub fn records(&self) -> &[ConfigRecord] {
        &self.records
    }

    /// The hash the plane reported for this set, if it is known.
    pub const fn stored_hash(&self) -> Option<u32> {
        match self.push {
            Push::Stored { hash } => Some(hash),
            _ => None,
        }
    }

    /// True when the plane's hash does not match what this set
    /// produces, so the set has to be written.
    pub const fn needs_push(&self, plane_hash: u32) -> bool {
        if self.records.is_empty() {
            return false;
        }
        match self.push {
            Push::Unknown { .. } => true,
            Push::Stored { hash } => hash != plane_hash,
            Push::Sent { .. } | Push::Refused => false,
        }
    }

    /// True when the client has stopped trying.
    pub const fn is_refused(&self) -> bool {
        matches!(self.push, Push::Refused)
    }

    /// The set went out to a plane that reported the hash `before`.
    pub fn note_sent(&mut self, before: u32, now_ms: u64) {
        let unanswered = match self.push {
            Push::Unknown { unanswered } => unanswered,
            _ => 0,
        };
        self.push = Push::Sent {
            before,
            at_ms: now_ms,
            stored: false,
            unanswered,
        };
    }

    /// The plane raised `config stored`.
    pub fn note_stored_event(&mut self) {
        if let Push::Sent { stored, .. } = &mut self.push {
            *stored = true;
        }
    }

    /// The plane went away: what became of a push that was under way is
    /// not known, and says nothing about the set.
    pub fn note_plane_lost(&mut self) {
        if let Push::Sent { unanswered, .. } = self.push {
            self.push = Push::Unknown { unanswered };
        }
    }

    /// The set cannot be written at all.
    pub fn refuse(&mut self) {
        self.push = Push::Refused;
    }

    /// The moment an unanswered push is given up on, while one is out.
    pub const fn answer_due_ms(&self) -> Option<u64> {
        match self.push {
            Push::Sent { at_ms, .. } => Some(at_ms + PUSH_SETTLE_MS),
            _ => None,
        }
    }

    /// INFO was read and the plane's hash is `hash`.
    pub fn note_info(&mut self, hash: u32, now_ms: u64) -> PushAnswer {
        let Push::Sent {
            before,
            at_ms,
            stored,
            unanswered,
        } = self.push
        else {
            return PushAnswer::Nothing;
        };
        if stored || hash != before {
            self.push = Push::Stored { hash };
            return PushAnswer::Stored;
        }
        if now_ms < at_ms + PUSH_SETTLE_MS {
            return PushAnswer::Nothing;
        }
        let unanswered = unanswered + 1;
        if unanswered >= PUSH_TRIES {
            self.push = Push::Refused;
            return PushAnswer::Refused;
        }
        self.push = Push::Unknown { unanswered };
        PushAnswer::Nothing
    }

    /// The whole write, commit record last. Without the commit the
    /// plane discards the set (ADR 0003 CONFIG 0x8F).
    pub fn write_set(&self) -> Vec<ConfigRecord> {
        let mut out = self.records.clone();
        out.push(ConfigRecord::Commit);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use granite_proto::{BlinkDetection, PowerLimit};

    fn set() -> DesiredConfig {
        DesiredConfig::new(
            alloc::vec![
                ConfigRecord::PowerLimit(PowerLimit {
                    slot: 0,
                    watts: 7_500
                }),
                ConfigRecord::BlinkDetection(BlinkDetection {
                    min_period_ms: 300,
                    max_period_ms: 3_000
                }),
                // A commit the caller slipped in is dropped: the client
                // owns where the set ends.
                ConfigRecord::Commit,
            ],
            None,
        )
    }

    #[test]
    fn a_set_is_pushed_until_the_hash_matches() {
        let mut config = set();
        assert_eq!(config.records().len(), 2);
        assert!(config.needs_push(0x1234), "no hash is known yet");
        assert!(matches!(
            config.write_set().last(),
            Some(ConfigRecord::Commit)
        ));

        config.note_sent(0x1234, 100);
        assert!(!config.needs_push(0x1234), "one push at a time");
        assert_eq!(config.note_info(0x1234, 200), PushAnswer::Nothing);
        assert_eq!(config.note_info(0xABCD, 300), PushAnswer::Stored);
        assert_eq!(config.stored_hash(), Some(0xABCD));
        assert!(!config.needs_push(0xABCD));
        assert!(config.needs_push(0x1111), "the plane lost the set");
    }

    #[test]
    fn a_plane_that_never_takes_the_set_is_given_up_on() {
        let mut config = set();
        let mut now = 0;
        for left in (0..PUSH_TRIES).rev() {
            assert!(config.needs_push(0x1234));
            config.note_sent(0x1234, now);
            now += PUSH_SETTLE_MS;
            let last = left == 0;
            assert_eq!(
                config.note_info(0x1234, now),
                if last {
                    PushAnswer::Refused
                } else {
                    PushAnswer::Nothing
                },
                "not before the last push had its time"
            );
            assert_eq!(config.is_refused(), last);
        }
        assert!(!config.needs_push(0x1234));
        assert_eq!(config.note_info(0x1234, now), PushAnswer::Nothing, "once");
    }

    #[test]
    fn a_set_the_plane_already_held_is_stored_by_the_event() {
        let mut config = set();
        config.note_stored_event();
        config.note_sent(0x1234, 0);
        assert_eq!(
            config.note_info(0x1234, 10),
            PushAnswer::Nothing,
            "an event from before the push is not about it"
        );
        config.note_stored_event();
        assert_eq!(config.note_info(0x1234, 20), PushAnswer::Stored);
        assert_eq!(config.stored_hash(), Some(0x1234));
    }

    #[test]
    fn a_lost_plane_does_not_count_as_a_refusal() {
        let mut config = set();
        for _ in 0..PUSH_TRIES * 2 {
            config.note_sent(0x1234, 0);
            config.note_plane_lost();
            assert!(config.needs_push(0x1234));
        }
        assert!(!config.is_refused());
    }

    #[test]
    fn an_empty_set_is_never_pushed() {
        let config = DesiredConfig::new(Vec::new(), None);
        assert!(!config.needs_push(0));
    }
}
