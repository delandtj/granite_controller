//! Is the running image to be kept (ADR 0001 component 11)?
//!
//! ```text
//! Settled(Valid) <-- written -- Probation{deadline} -- deadline --> Failed
//! ```
//!
//! An image that fails is rolled back, and nothing takes that back: a
//! "mark valid" that comes later finds [`Image::Failed`].

/// What `otadata` says about an image that is not on probation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Settled {
    /// Runs from a `factory` partition.
    Factory,
    /// Marked valid.
    Valid,
    /// Marked invalid, and running all the same.
    Invalid,
    /// No record, which is what a bench flash leaves behind.
    #[default]
    Unknown,
}

/// The running image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Image {
    /// Nothing to decide.
    Settled(Settled),
    /// It has until the deadline to prove itself.
    Probation {
        /// Monotonic \[ms\].
        deadline_ms: u64,
    },
    /// It did not; the rollback is on its way.
    Failed,
}

/// What the image has shown so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Proofs {
    /// The plane link hardware answered.
    pub link_hw: bool,
    /// Ethernet has link and an address.
    pub link: bool,
    /// A broker is configured.
    pub want_broker: bool,
    /// The broker connected.
    pub broker: bool,
    /// An authenticated HTTPS request was served.
    pub https: bool,
}

impl Proofs {
    /// Why the image is good, when it is.
    pub const fn passed(&self) -> Option<&'static str> {
        if !self.link_hw || !self.link {
            None
        } else if self.want_broker && self.broker {
            Some("the plane link hardware, the network link and the broker")
        } else if self.https {
            Some("the plane link hardware, the network link and an authenticated https request")
        } else {
            None
        }
    }
}

/// What can happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageEvent {
    /// Time passes.
    Tick(Proofs),
    /// `otadata` says valid now: the ladder's own doing, or by hand.
    MarkedValid,
}

/// What to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageAction {
    /// Mark the image valid, then report [`ImageEvent::MarkedValid`].
    /// Asked for on every tick until that works.
    Confirm {
        /// What it showed.
        why: &'static str,
    },
    /// Mark it invalid and restart.
    RollBack,
}

/// One step.
pub fn step(image: Image, event: ImageEvent, now_ms: u64) -> (Image, Option<ImageAction>) {
    match (image, event) {
        (Image::Probation { deadline_ms }, ImageEvent::Tick(proofs)) => match proofs.passed() {
            // Also past the deadline: what it showed since the last tick
            // counts. One that cannot be marked keeps asking until the
            // hardware watchdog resets it, which rolls it back.
            Some(why) => (image, Some(ImageAction::Confirm { why })),
            None if now_ms >= deadline_ms => (Image::Failed, Some(ImageAction::RollBack)),
            None => (image, None),
        },
        (Image::Settled(_) | Image::Probation { .. }, ImageEvent::MarkedValid) => {
            (Image::Settled(Settled::Valid), None)
        }
        (image, _) => (image, None),
    }
}
