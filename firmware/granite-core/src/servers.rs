//! The two web servers: up, down for a firmware pull (ADR 0001 component
//! 27), or to be started again.
//!
//! Starting takes a while and happens outside the lock, so it is a stage
//! of its own: a pull that begins meanwhile gets its memory, because a
//! server that comes up while [`Servers::Paused`] is stopped again.

/// How long after a failed start the next one is tried \[ms\].
pub const RETRY_MS: u64 = 10_000;

/// Where the servers are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Servers {
    /// Not started yet.
    #[default]
    Off,
    /// Being started.
    Starting,
    /// Serving.
    Running,
    /// Stopped for a firmware pull.
    Paused,
    /// Could not be started.
    Failed {
        /// When to try again \[ms\].
        retry_at_ms: u64,
    },
}

/// What can happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServersEvent {
    /// Bring them up: at boot, and after a pull that failed.
    Start,
    /// How that went.
    Started {
        /// They serve.
        ok: bool,
    },
    /// A firmware pull wants the memory.
    Pause,
    /// Time passes.
    Tick,
}

/// What to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServersAction {
    /// Start them, then report [`ServersEvent::Started`].
    Start,
    /// Stop them.
    Stop,
}

/// One step.
pub fn step(
    servers: Servers,
    event: ServersEvent,
    now_ms: u64,
) -> (Servers, Option<ServersAction>) {
    let start = (Servers::Starting, Some(ServersAction::Start));
    let failed = Servers::Failed {
        retry_at_ms: now_ms + RETRY_MS,
    };
    match (servers, event) {
        (Servers::Off | Servers::Paused | Servers::Failed { .. }, ServersEvent::Start) => start,
        (Servers::Failed { retry_at_ms }, ServersEvent::Tick) if now_ms >= retry_at_ms => start,
        (Servers::Paused, ServersEvent::Started { ok: true }) => {
            (Servers::Paused, Some(ServersAction::Stop))
        }
        (Servers::Starting | Servers::Failed { .. }, ServersEvent::Started { ok: true }) => {
            (Servers::Running, None)
        }
        (Servers::Starting, ServersEvent::Started { ok: false }) => (failed, None),
        (Servers::Running, ServersEvent::Pause) => (Servers::Paused, Some(ServersAction::Stop)),
        (_, ServersEvent::Pause) => (Servers::Paused, None),
        (servers, _) => (servers, None),
    }
}
