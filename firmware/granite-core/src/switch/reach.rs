//! Whether a block switch answers, and whether it is one the controller
//! may write to (ADR 0006 components 16, 17, 22 and 24).
//!
//! Two questions, answered apart because neither says anything about the
//! other:
//!
//! ```text
//! Link:  Off -> Probing --first answer--> Up --3 failures--> Lost
//!                  |                       ^                  | |
//!                  +------3 failures-------|------------------+ |
//!                                          +---first answer-----+
//! Unit:  the wrong MAC; an unsupported model or firmware; a page that
//!        does not parse. Any of the three stops writes, and each goes
//!        away by its own evidence only.
//! ```
//!
//! The Modbus fault bits, the published flags and "may I write" are all
//! read off the state ([`Reach::fault_bits`], [`Reach::write_block`]);
//! nothing keeps a copy.

use alloc::string::String;

use super::model::{DesiredIp, DesiredIpMode};
use crate::modbus_map::fault_bits;

/// Failed polls in a row before the switch counts as unreachable.
pub const UNREACHABLE_AFTER: u32 = 3;

/// Longest wait after a failure \[s\]; it doubles up to this.
pub const BACKOFF_MAX_S: u64 = 60;

/// The failures so far and when the next attempt is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tries {
    /// Failed polls in a row.
    pub fails: u32,
    /// The last wait \[s\], 0 before the first one.
    backoff_s: u64,
    /// Nothing is attempted before this \[ms\].
    pub retry_at_ms: u64,
}

/// Does it answer?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// No switch configured: nothing is polled and nothing is wrong.
    Off,
    /// Configured, no answer yet and not given up either.
    Probing(Tries),
    /// It answers; `fails` counts towards [`Link::Lost`].
    Up(Tries),
    /// [`UNREACHABLE_AFTER`] polls failed. Still tried, with backoff.
    Lost(Tries),
}

/// What `info.cgi` said about the model and firmware.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Support {
    /// Not read yet.
    Unread,
    /// A profile this image may write to.
    Verified,
    /// No profile, or a read-only one.
    ReadOnly,
}

/// A page the poll reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// `info.cgi`.
    Info,
    /// The port statistics.
    Stats,
    /// The MAC table.
    Macs,
    /// The configuration pages.
    Config,
}

/// How a poll failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// Nothing came back.
    NoAnswer,
    /// The credentials were refused.
    Auth,
    /// The page is not one this image can read.
    Unreadable,
    /// Anything else the web server did wrong.
    Other,
}

/// Why nothing may be written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteBlock {
    /// The section is off.
    Off,
    /// `info.cgi` has not been read, so nobody knows what this is.
    NotRead,
    /// Its MAC is not the one the section names.
    WrongUnit,
    /// The model and firmware have no verified profile.
    ReadOnly,
    /// A page did not parse, so this is not the firmware it claims.
    BadPage(Page),
}

/// The whole state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reach {
    /// Does it answer?
    pub link: Link,
    /// Its MAC is not the configured one.
    pub wrong_unit: bool,
    /// What its model and firmware allow.
    pub support: Support,
    /// The page that last failed to parse and has not parsed since.
    pub bad_page: Option<Page>,
}

/// What can happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachEvent {
    /// The section was turned off.
    Disabled,
    /// The section names a switch (another host, another login): start
    /// over.
    Fresh,
    /// A page was read.
    Read(Page),
    /// A page was not.
    Failed(Page, Failure),
    /// `info.cgi` said which unit this is.
    Identified {
        /// The MAC is not the configured one.
        wrong_unit: bool,
        /// The model and firmware have a verified profile.
        verified: bool,
    },
}

/// What the worker has to announce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachAction {
    /// It answers (again).
    Reachable,
    /// It does not.
    Unreachable,
}

impl Reach {
    /// No switch.
    pub const fn off() -> Self {
        Reach {
            link: Link::Off,
            wrong_unit: false,
            support: Support::Unread,
            bad_page: None,
        }
    }

    /// True while it answers.
    pub const fn is_up(&self) -> bool {
        matches!(self.link, Link::Up(_))
    }

    /// Whether the next attempt is due.
    pub const fn may_try(&self, now_ms: u64) -> bool {
        match self.link {
            Link::Off => false,
            Link::Probing(t) | Link::Up(t) | Link::Lost(t) => now_ms >= t.retry_at_ms,
        }
    }

    /// Failed polls in a row.
    pub const fn fails(&self) -> u32 {
        match self.link {
            Link::Off => 0,
            Link::Probing(t) | Link::Up(t) | Link::Lost(t) => t.fails,
        }
    }

    /// The published `fw_unknown` flag.
    pub const fn fw_unknown(&self) -> bool {
        matches!(self.support, Support::ReadOnly) || self.bad_page.is_some()
    }

    /// The two switch bits of the Modbus fault word, as this switch
    /// alone would set them.
    pub const fn fault_bits(&self) -> u16 {
        let mut bits = 0;
        if matches!(self.link, Link::Lost(_)) {
            bits |= fault_bits::SWITCH_UNREACHABLE;
        }
        if self.wrong_unit || self.fw_unknown() {
            bits |= fault_bits::SWITCH_UNSUPPORTED;
        }
        bits
    }

    /// Why nothing may be written, if so.
    pub const fn write_block(&self) -> Option<WriteBlock> {
        if matches!(self.link, Link::Off) {
            return Some(WriteBlock::Off);
        }
        if self.wrong_unit {
            return Some(WriteBlock::WrongUnit);
        }
        match (self.support, self.bad_page) {
            (Support::Unread, _) => Some(WriteBlock::NotRead),
            (Support::ReadOnly, _) => Some(WriteBlock::ReadOnly),
            (Support::Verified, Some(page)) => Some(WriteBlock::BadPage(page)),
            (Support::Verified, None) => None,
        }
    }
}

/// One step.
pub fn step(mut state: Reach, event: ReachEvent, now_ms: u64) -> (Reach, Option<ReachAction>) {
    match event {
        ReachEvent::Disabled => return (Reach::off(), None),
        ReachEvent::Fresh => {
            return (
                Reach {
                    link: Link::Probing(Tries::default()),
                    ..Reach::off()
                },
                None,
            );
        }
        // A result that comes in after the section was turned off.
        _ if state.link == Link::Off => return (state, None),
        ReachEvent::Identified {
            wrong_unit,
            verified,
        } => {
            state.wrong_unit = wrong_unit;
            state.support = if verified {
                Support::Verified
            } else {
                Support::ReadOnly
            };
        }
        ReachEvent::Read(page) => {
            if state.bad_page == Some(page) {
                state.bad_page = None;
            }
            let was_up = state.is_up();
            state.link = Link::Up(Tries::default());
            return (state, (!was_up).then_some(ReachAction::Reachable));
        }
        ReachEvent::Failed(page, why) => {
            if why == Failure::Unreadable {
                state.bad_page = Some(page);
            }
            let (mut tries, was_lost) = match state.link {
                Link::Off => return (state, None),
                Link::Probing(t) | Link::Up(t) => (t, false),
                Link::Lost(t) => (t, true),
            };
            tries.fails = tries.fails.saturating_add(1);
            if matches!(why, Failure::NoAnswer | Failure::Auth) {
                tries.backoff_s = (tries.backoff_s.max(1) * 2).min(BACKOFF_MAX_S);
                tries.retry_at_ms = now_ms + tries.backoff_s * 1000;
            }
            let lost = was_lost || tries.fails >= UNREACHABLE_AFTER;
            state.link = match state.link {
                _ if lost => Link::Lost(tries),
                Link::Up(_) => Link::Up(tries),
                _ => Link::Probing(tries),
            };
            return (
                state,
                (lost && !was_lost).then_some(ReachAction::Unreachable),
            );
        }
    }
    (state, None)
}

/// The other address this switch can be at, when `current` does not
/// answer. A plan may have moved it to `desired.ip` while the section
/// still names the old `host`, and an unsaved move is undone by a reboot
/// of the switch. `None` when there is only one.
pub fn other_address(current: &str, host: &str, desired: Option<&DesiredIp>) -> Option<String> {
    let host = host.trim();
    let planned = desired
        .filter(|ip| ip.mode == DesiredIpMode::Static)
        .and_then(|ip| ip.addr.split('/').next())
        .map(str::trim)
        .filter(|addr| !addr.is_empty())
        .unwrap_or(host);
    [host, planned]
        .into_iter()
        .find(|addr| *addr != current)
        .map(String::from)
}

/// One request of [`with_login`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// The page itself.
    Page,
    /// The login.
    Login,
}

/// Read a page, logging in when the switch has forgotten the session.
///
/// `send` makes one request and says whether the login page came back
/// instead. The switch forgets sessions by itself (a reboot, an idle
/// timeout), so a login page is answered with one login and one retry,
/// whatever was believed about the session before. False when the login
/// page still comes back after that: the credentials are wrong.
pub fn with_login<E>(mut send: impl FnMut(Ask) -> Result<bool, E>) -> Result<bool, E> {
    if !send(Ask::Page)? {
        return Ok(true);
    }
    send(Ask::Login)?;
    Ok(!send(Ask::Page)?)
}
