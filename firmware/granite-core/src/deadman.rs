//! The dead-man of a static address (ADR 0001 component 6).
//!
//! A static address that nobody can reach is a board that is gone. When
//! neither the gateway answers nor anybody connects for `t_deadman_s`,
//! the controller asks for DHCP instead.
//!
//! ```text
//!            conditions met                 limit passed
//! Disarmed ----------------> Armed{alive} --------------> Fired
//!    ^                         |                            |
//!    +--- link or address lost +                            |
//!    +------------------- new configuration ----------------+
//! ```
//!
//! The alive time starts at the moment of arming, so the hours a cable
//! was out are not counted as silence of the gateway. `Fired` holds
//! until a new configuration is applied: the board then has a DHCP
//! address, and it stays there through a link that comes and goes.

use crate::config::{IpMode, NetCfg};

/// How often the gateway is probed \[ms\]. An accepted connection within
/// the last period stands in for a probe.
pub const PROBE_PERIOD_MS: u64 = 60_000;

/// Unanswered probes it takes at the least, however short the limit is.
pub const MIN_MISSES: u8 = 2;

/// Why the dead-man is not counting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disarmed {
    /// A new configuration was applied (or the board just started) and
    /// has not been looked at.
    Fresh,
    /// `t_deadman_s` is 0.
    Off,
    /// The address comes from DHCP.
    Dhcp,
    /// Static, with no gateway to probe. Counting connections alone
    /// would turn the timer into "nobody logged in for an hour, drop the
    /// address".
    NoGateway,
    /// No link, or no address on the interface yet.
    NoLink,
}

/// Where the dead-man is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeadMan {
    /// Not counting.
    Disarmed(Disarmed),
    /// Counting.
    Armed {
        /// Last sign of life, or the moment of arming \[ms\].
        alive_ms: u64,
        /// The last probe sent, if one was \[ms\].
        probed_ms: Option<u64>,
        /// Probes without an answer since the last sign of life.
        misses: u8,
    },
    /// DHCP was asked for.
    Fired,
}

/// What the network thread sees on one tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seen {
    /// What the configuration allows.
    pub rule: Rule,
    /// Link up, with an address on the interface.
    pub online: bool,
    /// When a server last accepted a connection \[ms\], if one did.
    pub conn_ms: Option<u64>,
}

/// What the `net` section says about the dead-man.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// It stays disarmed.
    Never(Disarmed),
    /// It fires after this long without a sign of life \[ms\].
    After(u64),
}

impl Rule {
    /// The rule of one `net` section. `has_gateway`: `net.gateway` is an
    /// address.
    pub const fn of(cfg: &NetCfg, has_gateway: bool) -> Self {
        if cfg.t_deadman_s == 0 {
            Rule::Never(Disarmed::Off)
        } else if !matches!(cfg.ip_mode, IpMode::Static) {
            Rule::Never(Disarmed::Dhcp)
        } else if !has_gateway {
            Rule::Never(Disarmed::NoGateway)
        } else {
            Rule::After(cfg.t_deadman_s as u64 * 1000)
        }
    }
}

/// What can happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeadManEvent {
    /// A net configuration was applied to the interface.
    Config,
    /// One pass of the network thread.
    Tick(Seen),
    /// The answer to [`DeadManAction::Probe`].
    Probed {
        /// The gateway answered.
        answered: bool,
    },
}

/// What the network thread has to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeadManAction {
    /// Ping the gateway and report [`DeadManEvent::Probed`].
    Probe,
    /// Ask for an address with DHCP.
    StartDhcp,
}

impl DeadMan {
    /// The state at boot.
    pub const fn new() -> Self {
        DeadMan::Disarmed(Disarmed::Fresh)
    }

    /// True once DHCP was asked for.
    pub const fn fired(&self) -> bool {
        matches!(self, DeadMan::Fired)
    }
}

impl Default for DeadMan {
    fn default() -> Self {
        Self::new()
    }
}

/// One step.
pub fn step(state: DeadMan, event: DeadManEvent, now_ms: u64) -> (DeadMan, Option<DeadManAction>) {
    match (state, event) {
        (_, DeadManEvent::Config) => (DeadMan::new(), None),
        (DeadMan::Fired, _) => (DeadMan::Fired, None),
        (DeadMan::Armed { .. }, DeadManEvent::Probed { answered: true }) => (
            DeadMan::Armed {
                alive_ms: now_ms,
                probed_ms: Some(now_ms),
                misses: 0,
            },
            None,
        ),
        (
            DeadMan::Armed {
                alive_ms, misses, ..
            },
            DeadManEvent::Probed { answered: false },
        ) => (
            DeadMan::Armed {
                alive_ms,
                probed_ms: Some(now_ms),
                misses: misses.saturating_add(1),
            },
            None,
        ),
        (state, DeadManEvent::Probed { .. }) => (state, None),
        (state, DeadManEvent::Tick(seen)) => tick(state, seen, now_ms),
    }
}

fn tick(state: DeadMan, seen: Seen, now_ms: u64) -> (DeadMan, Option<DeadManAction>) {
    let limit_ms = match seen.rule {
        Rule::Never(why) => return (DeadMan::Disarmed(why), None),
        Rule::After(_) if !seen.online => {
            return (DeadMan::Disarmed(Disarmed::NoLink), None);
        }
        Rule::After(ms) => ms,
    };
    let DeadMan::Armed {
        mut alive_ms,
        probed_ms,
        mut misses,
    } = state
    else {
        return (
            DeadMan::Armed {
                alive_ms: now_ms,
                probed_ms: None,
                misses: 0,
            },
            Some(DeadManAction::Probe),
        );
    };
    if let Some(conn) = seen.conn_ms
        && conn > alive_ms
    {
        alive_ms = conn;
        misses = 0;
    }
    if misses >= MIN_MISSES && now_ms.saturating_sub(alive_ms) >= limit_ms {
        return (DeadMan::Fired, Some(DeadManAction::StartDhcp));
    }
    let quiet_since = probed_ms.map_or(alive_ms, |p| p.max(alive_ms));
    let probe = now_ms.saturating_sub(quiet_since) >= PROBE_PERIOD_MS;
    (
        DeadMan::Armed {
            alive_ms,
            probed_ms,
            misses,
        },
        probe.then_some(DeadManAction::Probe),
    )
}
