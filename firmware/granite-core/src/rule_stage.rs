//! Where one rule is between two evaluations (ADR 0001 component 5).
//!
//! ```text
//!        condition      held for hold_s
//! Armed ----------> Holding -----------> Fired
//!   ^ ^               |                  |  ^
//!   | +-- condition --+          refused |  | accepted
//!   |     gone                           v  |
//!   +------------ cleared, or ack ------ Retry{at}
//! ```
//!
//! `Retry` is for the verbs that take power away
//! ([`crate::rules::RuleAction::takes_power`]): a leak rule whose
//! `force_off` was refused because the plane was busy asks again every
//! [`RETRY_MS`] for as long as its condition holds. Every other verb
//! fires once.

/// How long after a refused OFF verb it is asked for again \[ms\].
pub const RETRY_MS: u64 = 5_000;

/// Where one rule is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RuleStage {
    /// Waiting for the condition.
    #[default]
    Armed,
    /// The condition holds, not long enough yet.
    Holding {
        /// Since when \[ms\].
        since_ms: u64,
    },
    /// It fired, and waits to be armed again.
    Fired,
    /// It fired and its action was turned down.
    Retry {
        /// When to ask again \[ms\].
        at_ms: u64,
    },
}

/// What can happen to a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleEvent {
    /// One evaluation.
    Tick {
        /// The condition is true.
        holds: bool,
        /// The value is back past the hysteresis and the rule may arm
        /// itself.
        rearm: bool,
        /// How long the condition has to hold \[ms\].
        hold_ms: u64,
    },
    /// The operator acknowledged it.
    Ack,
    /// Its action was turned down and is worth asking for again.
    Refused,
    /// Its action was accepted.
    Accepted,
}

/// What the rule does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleFires {
    /// Its action, for the first time.
    First,
    /// Its action again, because it was turned down.
    Again,
}

impl RuleStage {
    /// True while it has not fired, or has been armed again.
    pub const fn is_armed(self) -> bool {
        matches!(self, RuleStage::Armed | RuleStage::Holding { .. })
    }
}

/// One step.
pub fn step(stage: RuleStage, event: RuleEvent, now_ms: u64) -> (RuleStage, Option<RuleFires>) {
    match (stage, event) {
        (_, RuleEvent::Ack) => (RuleStage::Armed, None),
        (RuleStage::Fired | RuleStage::Retry { .. }, RuleEvent::Refused) => (
            RuleStage::Retry {
                at_ms: now_ms + RETRY_MS,
            },
            None,
        ),
        (RuleStage::Retry { .. }, RuleEvent::Accepted) => (RuleStage::Fired, None),
        (stage, RuleEvent::Refused | RuleEvent::Accepted) => (stage, None),
        (
            stage,
            RuleEvent::Tick {
                holds,
                rearm,
                hold_ms,
            },
        ) => {
            // Armed again first, so that a rule that cleared in the tick
            // in which it fires again does fire.
            let stage = if rearm && !stage.is_armed() {
                RuleStage::Armed
            } else {
                stage
            };
            let since_ms = match stage {
                RuleStage::Armed if holds => now_ms,
                RuleStage::Holding { since_ms } if holds => since_ms,
                RuleStage::Armed | RuleStage::Holding { .. } => return (RuleStage::Armed, None),
                RuleStage::Retry { at_ms } if holds && now_ms >= at_ms => {
                    return (stage, Some(RuleFires::Again));
                }
                RuleStage::Fired | RuleStage::Retry { .. } => return (stage, None),
            };
            if now_ms.saturating_sub(since_ms) < hold_ms {
                (RuleStage::Holding { since_ms }, None)
            } else {
                (RuleStage::Fired, Some(RuleFires::First))
            }
        }
    }
}
