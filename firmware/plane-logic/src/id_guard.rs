//! The module ID as a condition for a slot carrying power (ADR 0002
//! decision 7e, dated 2026-11-26).
//!
//! ## Why the ID and nothing else
//!
//! Every other line between a host and its module fails *unsafe* when a
//! contact opens (docs/pm-interface.md, "Lost contact"): OV_KILL and
//! PGOOD are pulled up in the column, so an absent module reads "no
//! kill" and "good", and RUN is the module's own UVLO divider node,
//! which the host can only pull low. The ID divider is the one line that
//! says something when it goes: its 10k pull-up takes it to the
//! reference, which reads as open. So the interface document's rule for
//! every host is "ID open (or out of the table) = slot fault, the slot
//! stays off or is latched off. A module whose aux contact is gone then
//! cannot run unsupervised."
//!
//! ## What this module is
//!
//! Plain per-slot data: what the last *successful* ID read said
//! ([`IdVerdict`]) and how many successful reads in a row have said it
//! is not a module ([`SlotId`]). No clock and no bus, so the policy is
//! testable without a plane. [`crate::discovery::Plane::read_ids`] feeds
//! it, the sequencer asks it two questions:
//!
//! - may this slot be switched on? Only on [`IdVerdict::Valid`]. One bad
//!   read is enough to refuse, because refusing switches nothing off and
//!   a slot that stays off is the safe answer. [`IdVerdict::Unknown`] -
//!   no successful read yet, which on a present unit means its ID ADC
//!   does not answer - refuses too: a module the plane has never
//!   identified is a module it cannot supervise.
//! - must this slot be cut? Only after [`BAD_READS_TO_CUT`] successful
//!   reads in a row have said so, so one bad sample never takes a
//!   running node away.
//!
//! An I2C error is neither answer: it is not an open ID, it is a bus
//! that did not work, and it leaves the verdict and the streak exactly
//! as they were ([`crate::discovery::Plane::read_ids`] counts it as a
//! segment error instead). The streak is therefore over consecutive
//! *successful* reads.

/// Successful invalid ID reads in a row before a slot that is on is
/// switched off.
///
/// **Three**, and the reads are not the 1 Hz ones of ADR 0002 decision
/// 5: the first invalid read pulls the ID schedule forward to the bus
/// task's 50 ms cycle (the same mechanism a PG change uses), so reads
/// two and three come 50 and 100 ms behind it. The cut therefore lands
/// about 100 ms after the ID first reads bad and inside ~1.1 s of the
/// contact actually opening, the second of which is the 1 Hz schedule's
/// own latency.
///
/// Why not one: the ID net has a 100 nF to ground (docs/pm-interface.md)
/// and the reading is a 12-bit conversion on a bus that shares a
/// connector chain with four units; a single count landing in a gap must
/// not take a running node's rail away. Why not more: every read is one
/// poll cycle, and the whole point is that an unsupervised module does
/// not keep running.
pub const BAD_READS_TO_CUT: u8 = 3;

/// What the last successful ID read of a slot said.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IdVerdict {
    /// No ID read has succeeded yet: at boot, after the unit went away,
    /// or because the slot's ID ADC does not answer. The plane does not
    /// know what is in the slot, so it switches nothing on.
    #[default]
    Unknown,
    /// A module of the ID table ([`crate::drivers::idadc::id_valid`]).
    Valid,
    /// Open, shorted or out of the table: a slot fault.
    Invalid,
}

/// One slot's ID verdict and its invalid-read streak.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SlotId {
    /// What the last successful read said.
    verdict: IdVerdict,
    /// Successful invalid reads in a row, capped at [`BAD_READS_TO_CUT`].
    bad_reads: u8,
}

impl SlotId {
    /// A slot whose ID has never been read.
    pub const fn new() -> Self {
        SlotId {
            verdict: IdVerdict::Unknown,
            bad_reads: 0,
        }
    }

    /// Feed one **successful** ID read.
    ///
    /// A read error never comes here: it says nothing about the module
    /// and must neither start nor break a streak.
    pub fn read(&mut self, valid: bool) {
        if valid {
            self.verdict = IdVerdict::Valid;
            self.bad_reads = 0;
        } else {
            self.verdict = IdVerdict::Invalid;
            self.bad_reads = self.bad_reads.saturating_add(1).min(BAD_READS_TO_CUT);
        }
    }

    /// Forget everything: the unit went away, so the plane knows nothing
    /// about what is in the slot any more.
    pub fn forget(&mut self) {
        *self = SlotId::new();
    }

    /// What the last successful read said.
    pub const fn verdict(&self) -> IdVerdict {
        self.verdict
    }

    /// True only for a module the ID table knows: the one state a slot
    /// may be switched on in.
    pub const fn may_switch_on(&self) -> bool {
        matches!(self.verdict, IdVerdict::Valid)
    }

    /// True when a read has said the ID is open, shorted or out of the
    /// table; what SLOT 0x20 [`granite_proto::SlotStatus::ID_FAULT`]
    /// reports.
    pub const fn is_fault(&self) -> bool {
        matches!(self.verdict, IdVerdict::Invalid)
    }

    /// True once the streak is long enough to cut a slot that is on.
    pub const fn cut_due(&self) -> bool {
        self.is_fault() && self.bad_reads >= BAD_READS_TO_CUT
    }

    /// True while a verdict is being confirmed: the ID has read invalid
    /// but not often enough yet, which is when the ID schedule is pulled
    /// forward so the remaining reads come at the bus cycle.
    pub const fn confirming(&self) -> bool {
        self.is_fault() && self.bad_reads < BAD_READS_TO_CUT
    }

    /// Invalid reads counted so far, for a test or a log line.
    pub const fn bad_reads(&self) -> u8 {
        self.bad_reads
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A debounce of one is no debounce, and the cut has to happen
    /// inside about a second, which the pulled-forward 50 ms cycle only
    /// manages for a handful of reads.
    const _DEBOUNCE: () = {
        assert!(BAD_READS_TO_CUT >= 2);
        assert!(
            (BAD_READS_TO_CUT as u32 - 1) * crate::model::POLL_PERIOD_MS < 1_000,
            "the confirming reads must fit inside a second"
        );
    };

    #[test]
    fn a_slot_nobody_has_read_switches_nothing_on() {
        let id = SlotId::new();
        assert_eq!(id.verdict(), IdVerdict::Unknown);
        assert!(!id.may_switch_on());
        assert!(!id.is_fault() && !id.cut_due() && !id.confirming());
    }

    #[test]
    fn a_table_module_may_switch_on() {
        let mut id = SlotId::new();
        id.read(true);
        assert!(id.may_switch_on());
        assert!(!id.is_fault() && !id.cut_due());
    }

    #[test]
    fn the_cut_waits_for_the_whole_streak() {
        let mut id = SlotId::new();
        for n in 1..BAD_READS_TO_CUT {
            id.read(false);
            assert!(!id.may_switch_on(), "a bad read refuses at once");
            assert!(id.is_fault() && id.confirming());
            assert!(!id.cut_due(), "{n} reads is not enough to cut");
        }
        id.read(false);
        assert!(id.cut_due() && !id.confirming());
    }

    #[test]
    fn one_good_read_ends_the_streak() {
        let mut id = SlotId::new();
        id.read(false);
        id.read(false);
        id.read(true);
        assert_eq!(id.bad_reads(), 0);
        assert!(id.may_switch_on() && !id.cut_due());
        // And the count starts from scratch.
        for _ in 1..BAD_READS_TO_CUT {
            id.read(false);
            assert!(!id.cut_due());
        }
        id.read(false);
        assert!(id.cut_due());
    }

    #[test]
    fn a_unit_that_went_away_leaves_nothing_behind() {
        let mut id = SlotId::new();
        for _ in 0..BAD_READS_TO_CUT {
            id.read(false);
        }
        assert!(id.cut_due());
        id.forget();
        assert_eq!(id, SlotId::new());
        assert!(!id.cut_due() && !id.may_switch_on());
    }

    #[test]
    fn the_streak_does_not_run_away() {
        let mut id = SlotId::new();
        for _ in 0..100 {
            id.read(false);
        }
        assert_eq!(id.bad_reads(), BAD_READS_TO_CUT);
    }
}
