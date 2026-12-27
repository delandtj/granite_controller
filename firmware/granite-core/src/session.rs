//! The broker session as the MQTT worker sees it (ADR 0001 component 7).
//!
//! The client library reports from its own task. That report goes into a
//! [`SessionLatch`], which cannot be full: a queue that dropped the one
//! "connected" left the worker offline for as long as the session was up.
//! The latch counts, so a session that went and came back between two looks
//! is seen as a new one.

use core::sync::atomic::{AtomicU32, Ordering};

/// First wait before a reconnect is asked for \[s\].
pub const BACKOFF_MIN_S: u64 = 1;
/// Longest wait \[s\].
pub const BACKOFF_MAX_S: u64 = 60;

/// Up or down, with a count of the changes: odd is up. One task writes it.
#[derive(Debug, Default)]
pub struct SessionLatch(AtomicU32);

impl SessionLatch {
    /// Down, and nothing happened yet.
    pub const fn new() -> Self {
        SessionLatch(AtomicU32::new(0))
    }

    /// The library connected.
    pub fn up(&self) {
        self.bump(1);
    }

    /// The library disconnected, or a connection attempt failed.
    pub fn down(&self) {
        self.bump(0);
    }

    /// The count.
    pub fn get(&self) -> u32 {
        self.0.load(Ordering::Acquire)
    }

    fn bump(&self, parity: u32) {
        let mut next = self.0.load(Ordering::Relaxed).wrapping_add(1);
        if next & 1 != parity {
            next = next.wrapping_add(1);
        }
        self.0.store(next, Ordering::Release);
    }
}

/// Where the session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    /// The client's first attempt is under way.
    #[default]
    Connecting,
    /// Up.
    Up,
    /// Down; the reconnect ladder runs.
    Waiting {
        /// When to ask for an attempt \[ms\].
        retry_at_ms: u64,
    },
}

/// The session of one client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    /// Where it is.
    pub stage: Stage,
    /// The latch count this is about.
    seen: u32,
    /// The current step of the ladder \[s\].
    pub backoff_s: u64,
}

impl Default for Session {
    fn default() -> Self {
        Session {
            stage: Stage::Connecting,
            seen: 0,
            backoff_s: BACKOFF_MIN_S,
        }
    }
}

/// What the worker does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionAction {
    /// A session is up that was not there before: subscribe, publish what
    /// is retained.
    Opened,
    /// The session is gone, or the first attempt at one failed: from here
    /// on "no broker" is a fact and not merely unknown.
    Lost,
    /// Ask the library for an attempt now.
    Reconnect,
}

impl Session {
    /// True while there is one.
    pub const fn is_up(&self) -> bool {
        matches!(self.stage, Stage::Up)
    }
}

/// One look at the latch.
pub fn step(session: Session, latch: u32, now_ms: u64) -> (Session, Option<SessionAction>) {
    let mut next = Session {
        seen: latch,
        ..session
    };
    if latch != session.seen {
        if latch & 1 == 1 {
            next.stage = Stage::Up;
            next.backoff_s = BACKOFF_MIN_S;
            return (next, Some(SessionAction::Opened));
        }
        if matches!(session.stage, Stage::Waiting { .. }) {
            return (next, None);
        }
        next.stage = Stage::Waiting {
            retry_at_ms: now_ms + session.backoff_s * 1000,
        };
        return (next, Some(SessionAction::Lost));
    }
    match session.stage {
        Stage::Waiting { retry_at_ms } if now_ms >= retry_at_ms => {
            next.backoff_s = (session.backoff_s * 2).min(BACKOFF_MAX_S);
            next.stage = Stage::Waiting {
                retry_at_ms: now_ms + next.backoff_s * 1000,
            };
            (next, Some(SessionAction::Reconnect))
        }
        _ => (next, None),
    }
}
