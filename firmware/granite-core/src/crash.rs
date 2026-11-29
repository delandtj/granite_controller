//! The crash record (ADR 0007).
//!
//! A submerged controller that crashes reboots by itself, so the only
//! trace an operator can work from is what the next boot wrote down.
//! This module is that record: the type, its JSON (the same block for
//! `GET /api/v1/status`, `GET /api/v1/crash` and the retained
//! `<base>/crash` topic), the acknowledgement rules, the Modbus values
//! and the two RTC no-init frames the firmware fills in.
//!
//! Everything here is host-testable on purpose. `granite-fw` only does
//! the ESP-IDF glue: place the two byte buffers in `.rtc_noinit`,
//! install the panic hook that writes into one of them, read the
//! coredump summary, and keep [`CrashState`] in the `crash` NVS
//! namespace.
//!
//! ### The two RTC frames ([`rtc`])
//!
//! | Frame | Written by | Read by |
//! |---|---|---|
//! | panic, [`rtc::PANIC_SLOT`] bytes | the panic hook, without allocating | the next boot, when the reset reason is `panic` |
//! | live, [`rtc::LIVE_SLOT`] bytes | the heartbeat, every 10 s | the next boot, for the uptime and the version of the image that crashed |
//!
//! Both carry a magic word and a CRC-32, so the random contents of a
//! cold LP-RAM are never taken for a message, and the reader clears the
//! magic once it has the value.

use alloc::string::{String, ToString};
use serde::{Deserialize, Serialize};

use crate::hal::BootReason;

/// Longest panic message the record keeps (ADR 0007 component 2).
pub const PANIC_MAX: usize = 256;

/// Why the controller restarted, when nobody asked it to.
///
/// The wire names are [`BootReason`]'s, so `status.boot_reason` and
/// `crash.last.reason` read the same way; the numbers are the Modbus
/// codes of ADR 0007 component 6.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashReason {
    /// A Rust panic or an unhandled exception.
    Panic,
    /// The task watchdog fired.
    TaskWatchdog,
    /// The interrupt watchdog fired.
    IntWatchdog,
    /// The brown-out detector fired: power, not a bug.
    BrownOut,
    /// The chip reported a reset reason this firmware does not know.
    Unknown,
}

impl CrashReason {
    /// Lowercase wire name, the same string [`BootReason`] uses.
    pub const fn as_str(self) -> &'static str {
        match self {
            CrashReason::Panic => "panic",
            CrashReason::TaskWatchdog => "task_watchdog",
            CrashReason::IntWatchdog => "int_watchdog",
            CrashReason::BrownOut => "brown_out",
            CrashReason::Unknown => "unknown",
        }
    }

    /// The Modbus code of input register [`crate::modbus_map::CRASH_REASON_ADDR`]:
    /// 1 panic, 2 task watchdog, 3 interrupt watchdog, 4 brown-out,
    /// 5 unknown. 0 is "no record" and has no variant.
    pub const fn code(self) -> u16 {
        match self {
            CrashReason::Panic => 1,
            CrashReason::TaskWatchdog => 2,
            CrashReason::IntWatchdog => 3,
            CrashReason::BrownOut => 4,
            CrashReason::Unknown => 5,
        }
    }

    /// The crash reason of a boot reason, or `None` when the reset was
    /// planned (`power_on`, `software`: a reboot command, an OTA, a
    /// factory reset).
    pub const fn of_boot(reason: BootReason) -> Option<Self> {
        match reason {
            BootReason::PowerOn | BootReason::Software | BootReason::External => None,
            BootReason::Panic => Some(CrashReason::Panic),
            BootReason::TaskWatchdog => Some(CrashReason::TaskWatchdog),
            BootReason::IntWatchdog => Some(CrashReason::IntWatchdog),
            BootReason::BrownOut => Some(CrashReason::BrownOut),
            BootReason::Unknown => Some(CrashReason::Unknown),
        }
    }
}

impl core::fmt::Display for CrashReason {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What one unplanned restart left behind (ADR 0007 component 2).
///
/// Every field is optional in the sense that the sources are: a
/// brown-out has no dump, no panic message and no task, and an image
/// that never reached an SNTP sync has no wall time. The shape stays the
/// same so a reader never has to guess which fields exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrashRecord {
    /// Panic, watchdog, brown-out.
    pub reason: CrashReason,
    /// The panic hook's message, when there was one.
    pub panic: Option<String>,
    /// Crashed task, from the coredump summary.
    pub task: Option<String>,
    /// Program counter at the exception.
    pub pc: u32,
    /// Return address at the exception.
    pub ra: u32,
    /// Exception cause (`mcause`).
    pub cause: u32,
    /// Faulting address (`mtval`).
    pub mtval: u32,
    /// First 16 hex digits of the crashed image's ELF SHA-256: the
    /// `key_id` of `GET /api/v1/firmware`.
    pub image_sha: String,
    /// Firmware version of the image that crashed, which after an OTA
    /// is not the one now running.
    pub fw: String,
    /// Uptime before the crash, from the live RTC frame. `None` when
    /// the RTC domain lost it (power loss, brown-out).
    pub uptime_s: Option<u32>,
    /// Wall time of the reboot, patched in the first time SNTP syncs in
    /// the boot that wrote the record. `None` when it never synced.
    pub boot_unix: Option<u64>,
    /// Boot counter value of the boot that recorded it.
    pub boot_count: u32,
    /// A coredump for this crash is in flash (`GET /api/v1/coredump`).
    pub dump: bool,
}

impl Default for CrashRecord {
    fn default() -> Self {
        CrashRecord {
            reason: CrashReason::Unknown,
            panic: None,
            task: None,
            pc: 0,
            ra: 0,
            cause: 0,
            mtval: 0,
            image_sha: String::new(),
            fw: String::new(),
            uptime_s: None,
            boot_unix: None,
            boot_count: 0,
            dump: false,
        }
    }
}

impl CrashRecord {
    /// An empty record for `reason`.
    pub fn new(reason: CrashReason) -> Self {
        CrashRecord {
            reason,
            ..CrashRecord::default()
        }
    }

    /// Cap the strings so a record read back from NVS (or made by a
    /// future firmware) can never grow the payload without bound.
    pub fn normalise(&mut self) {
        if let Some(panic) = self.panic.as_mut() {
            truncate(panic, PANIC_MAX);
        }
        if let Some(task) = self.task.as_mut() {
            truncate(task, 32);
        }
        truncate(&mut self.image_sha, 32);
        truncate(&mut self.fw, 32);
    }

    /// One line for the console, the log and the `sys` event: what an
    /// operator needs to tell "bug" from "power".
    pub fn summary(&self) -> String {
        use core::fmt::Write as _;
        let mut s = String::new();
        let _ = write!(s, "{}", self.reason);
        if let Some(panic) = self.panic.as_deref() {
            let _ = write!(s, ": {panic}");
        }
        if let Some(task) = self.task.as_deref() {
            let _ = write!(s, ", task {task}");
        }
        if self.pc != 0 || self.ra != 0 {
            let _ = write!(
                s,
                ", pc {:#010x}, ra {:#010x}, cause {}, mtval {:#010x}",
                self.pc, self.ra, self.cause, self.mtval
            );
        }
        if !self.fw.is_empty() {
            let _ = write!(s, ", fw {}", self.fw);
        }
        if !self.image_sha.is_empty() {
            let _ = write!(s, ", image {}", self.image_sha);
        }
        match self.uptime_s {
            Some(up) => {
                let _ = write!(s, ", up {up} s before");
            }
            None => s.push_str(", uptime unknown"),
        }
        let _ = write!(s, ", boot {}", self.boot_count);
        if self.dump {
            s.push_str(", dump in flash");
        }
        s
    }

    /// What the `sys` event's `what` is: `coredump` while a dump exists,
    /// `crash` otherwise (ADR 0007 component 5).
    pub const fn event_what(&self) -> &'static str {
        if self.dump { "coredump" } else { "crash" }
    }
}

/// The whole record as the controller keeps it: the two counters and the
/// last crash.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrashState {
    /// Unplanned resets since the counter was last cleared.
    pub count: u32,
    /// Unplanned resets since the last acknowledgement.
    pub unacked: u32,
    /// The last one, `None` when there has never been one (or after a
    /// clear).
    pub last: Option<CrashRecord>,
}

impl CrashState {
    /// Add one unplanned restart: both counters go up and the record
    /// replaces the previous one.
    pub fn record(&mut self, mut record: CrashRecord) {
        record.normalise();
        self.count = self.count.saturating_add(1);
        self.unacked = self.unacked.saturating_add(1);
        self.last = Some(record);
    }

    /// An operator saw it: `unacked` goes to zero, the record and the
    /// total stay.
    pub fn ack(&mut self) {
        self.unacked = 0;
    }

    /// Start again: both counters zero and no record.
    pub fn clear(&mut self) {
        self.count = 0;
        self.unacked = 0;
        self.last = None;
    }

    /// True while a crash nobody has acknowledged is on the record:
    /// what the red banner and Modbus fault bit 10 follow.
    pub const fn alarm(&self) -> bool {
        self.unacked > 0
    }

    /// The JSON block of `GET /api/v1/crash`, the `crash` key of
    /// `GET /api/v1/status` and the retained `<base>/crash` topic.
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::json!({
            "count": self.count,
            "unacked": self.unacked,
            "last": self.last,
        })
    }

    /// The same, serialised. This is what the MQTT topic carries.
    pub fn to_json(&self) -> String {
        self.to_value().to_string()
    }

    /// How the record is stored (one NVS blob) and how it comes back.
    pub fn encode(&self) -> String {
        self.to_json()
    }

    /// Read a stored record. A blob that does not parse is no record at
    /// all rather than a boot failure: the counters restart, which is
    /// visible, and nothing else depends on them.
    pub fn decode(text: &str) -> Option<Self> {
        let mut state: CrashState = serde_json::from_str(text).ok()?;
        if let Some(last) = state.last.as_mut() {
            last.normalise();
        }
        Some(state)
    }

    /// The three Modbus input registers of ADR 0007 component 6.
    pub const fn regs(&self) -> CrashRegs {
        CrashRegs {
            unacked: saturate(self.unacked),
            count: saturate(self.count),
            reason: match &self.last {
                Some(last) => last.reason.code(),
                None => 0,
            },
        }
    }
}

/// `n` as a register value, saturating at 65535.
const fn saturate(n: u32) -> u16 {
    if n > u16::MAX as u32 {
        u16::MAX
    } else {
        n as u16
    }
}

/// What input registers 17, 18 and 19 read (ADR 0007 component 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CrashRegs {
    /// Register 17: unacknowledged unplanned resets.
    pub unacked: u16,
    /// Register 18: unplanned resets in total.
    pub count: u16,
    /// Register 19: the reason code of the last one, 0 for none.
    pub reason: u16,
}

/// Cut `s` to at most `max` bytes, on a character boundary.
fn truncate(s: &mut String, max: usize) {
    if s.len() <= max {
        return;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    s.truncate(end);
}

// ---------------------------------------------------------------------
// The RTC no-init frames
// ---------------------------------------------------------------------

/// The two frames the firmware keeps in RTC no-init memory.
///
/// Both have the same framing, little-endian:
///
/// ```text
/// 0..4    magic word
/// 4..8    CRC-32 of bytes 8..10 and the payload
/// 8..10   payload length
/// 10..    payload
/// ```
///
/// The magic is written **last**, so a frame a reset interrupted
/// half-way never validates. A reader that accepted a frame clears the
/// magic ([`clear`]), which is what keeps one crash from being reported
/// twice.
pub mod rtc {
    /// Bytes of framing in front of a payload.
    pub const HEADER: usize = 10;

    /// Bytes the panic frame takes in RTC memory (ADR 0007 component 1:
    /// a fixed 256-byte buffer).
    pub const PANIC_SLOT: usize = 256;
    /// Magic of the panic frame, "CRP1".
    pub const PANIC_MAGIC: u32 = 0x3150_5243;

    /// Bytes the live frame takes.
    pub const LIVE_SLOT: usize = 64;
    /// Magic of the live frame, "CRL1".
    pub const LIVE_MAGIC: u32 = 0x314c_5243;

    /// Longest panic message a [`PANIC_SLOT`] frame holds.
    pub const PANIC_PAYLOAD: usize = PANIC_SLOT - HEADER;

    /// CRC-32 (IEEE, reflected), bitwise: no table, no allocation, and
    /// callable from a panic hook.
    pub fn crc32(parts: &[&[u8]]) -> u32 {
        let mut crc = CRC32_INIT;
        for part in parts {
            crc = crc32_update(crc, part);
        }
        !crc
    }

    /// Start value of a CRC-32 fed piece by piece with
    /// [`crc32_update`]; the result is the bitwise NOT of the last state.
    pub const CRC32_INIT: u32 = 0xffff_ffff;

    /// Feed `data` into a running CRC-32 state (see [`CRC32_INIT`]).
    pub fn crc32_update(mut crc: u32, data: &[u8]) -> u32 {
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        crc
    }

    /// Close a frame whose payload is already in place: length, CRC,
    /// then the magic.
    pub fn finish(buf: &mut [u8], magic: u32, len: usize) {
        if buf.len() < HEADER {
            return;
        }
        let len = len.min(buf.len() - HEADER);
        buf[8..10].copy_from_slice(&(len as u16).to_le_bytes());
        let crc = {
            let (head, payload) = buf.split_at(HEADER);
            crc32(&[&head[8..10], &payload[..len]])
        };
        buf[4..8].copy_from_slice(&crc.to_le_bytes());
        buf[0..4].copy_from_slice(&magic.to_le_bytes());
    }

    /// The payload of a valid frame: magic, length and CRC all have to
    /// agree, which is what tells a message from the random contents of
    /// a cold LP-RAM.
    pub fn payload(buf: &[u8], magic: u32) -> Option<&[u8]> {
        if buf.len() < HEADER {
            return None;
        }
        if u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) != magic {
            return None;
        }
        let len = u16::from_le_bytes([buf[8], buf[9]]) as usize;
        if len > buf.len() - HEADER {
            return None;
        }
        let want = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]);
        let payload = &buf[HEADER..HEADER + len];
        if crc32(&[&buf[8..10], payload]) != want {
            return None;
        }
        Some(payload)
    }

    /// Drop the magic, so the frame is read once.
    pub fn clear(buf: &mut [u8]) {
        if buf.len() >= 4 {
            buf[0..4].fill(0);
        }
    }

    /// Writes a panic message into a frame without allocating.
    ///
    /// [`core::fmt::Write`] so the hook can `write!` the payload, the
    /// location and the task name into it; anything past the end of the
    /// buffer is dropped (on a character boundary) and is not an error.
    /// The hook may be running because the heap is gone, so nothing in
    /// here may allocate.
    pub struct PanicWriter<'a> {
        buf: &'a mut [u8],
        len: usize,
    }

    impl<'a> PanicWriter<'a> {
        /// Start a frame in `buf`.
        pub fn new(buf: &'a mut [u8]) -> Self {
            PanicWriter { buf, len: 0 }
        }

        /// Bytes written so far.
        pub const fn len(&self) -> usize {
            self.len
        }

        /// True while nothing has been written.
        pub const fn is_empty(&self) -> bool {
            self.len == 0
        }

        /// Close the frame: after this the next boot can read it.
        pub fn finish(self) {
            finish(self.buf, PANIC_MAGIC, self.len);
        }
    }

    impl core::fmt::Write for PanicWriter<'_> {
        fn write_str(&mut self, s: &str) -> core::fmt::Result {
            let room = self.buf.len().saturating_sub(HEADER + self.len);
            let mut take = room.min(s.len());
            while take > 0 && !s.is_char_boundary(take) {
                take -= 1;
            }
            if take == 0 {
                return Ok(());
            }
            let at = HEADER + self.len;
            self.buf[at..at + take].copy_from_slice(&s.as_bytes()[..take]);
            self.len += take;
            Ok(())
        }
    }

    /// The panic message of the previous boot, if the frame validates.
    pub fn panic_message(buf: &[u8]) -> Option<&str> {
        core::str::from_utf8(payload(buf, PANIC_MAGIC)?).ok()
    }

    /// Write the live frame: the uptime and the running version, so the
    /// next boot knows both even when no dump was written (brown-out,
    /// interrupt watchdog).
    pub fn write_live(buf: &mut [u8], uptime_s: u32, fw: &str) {
        if buf.len() < HEADER + 4 {
            return;
        }
        let room = buf.len() - HEADER - 4;
        let mut take = room.min(fw.len());
        while take > 0 && !fw.is_char_boundary(take) {
            take -= 1;
        }
        buf[HEADER..HEADER + 4].copy_from_slice(&uptime_s.to_le_bytes());
        buf[HEADER + 4..HEADER + 4 + take].copy_from_slice(&fw.as_bytes()[..take]);
        finish(buf, LIVE_MAGIC, 4 + take);
    }

    /// The uptime and the running version of the previous boot.
    pub fn read_live(buf: &[u8]) -> Option<(u32, &str)> {
        let payload = payload(buf, LIVE_MAGIC)?;
        if payload.len() < 4 {
            return None;
        }
        let uptime = u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
        let fw = core::str::from_utf8(&payload[4..]).unwrap_or("");
        Some((uptime, fw))
    }
}

/// True when the coredump in flash is a new one: its identity (a CRC
/// over the image, [`rtc::crc32`]) is not the one the previous boot saw.
///
/// A dump stays in flash until the next one overwrites it, and not
/// every unplanned reset writes one (a hang that ends in a watchdog may
/// not get that far). Without this check the record of such a reset
/// carries the task, pc and image of an older crash. Seen on the bench
/// on 2026-11-29: a USB console hang ended in a task watchdog with no
/// new dump, and the record showed the earlier deliberate test's.
///
/// Every boot stores the identity it sees, so `seen` is `None` only on
/// a board that never stored one; a dump is then taken as new, which is
/// the old behaviour.
pub const fn dump_is_new(seen: Option<u32>, now: u32) -> bool {
    match seen {
        Some(seen) => seen != now,
        None => true,
    }
}

/// Build the record of this boot from what the sources could tell.
///
/// `reason` is this boot's reset reason, `panic` the message the hook
/// left in RTC memory (only trusted when the reason is `panic`: ADR 0007
/// component 1), `live` the uptime and version of the frame the previous
/// boot kept refreshing, and `dump` the coredump summary when there is
/// one in flash.
pub fn record_of_boot(
    reason: BootReason,
    panic: Option<&str>,
    live: Option<(u32, &str)>,
    dump: Option<DumpSummary<'_>>,
    running_fw: &str,
    boot_count: u32,
) -> Option<CrashRecord> {
    let reason = CrashReason::of_boot(reason)?;
    let mut record = CrashRecord::new(reason);
    if reason == CrashReason::Panic {
        record.panic = panic.map(ToString::to_string);
    }
    if let Some((uptime_s, fw)) = live {
        record.uptime_s = Some(uptime_s);
        if !fw.is_empty() {
            record.fw = fw.to_string();
        }
    }
    if record.fw.is_empty() {
        // No live frame (the RTC domain lost it): the image that
        // crashed is almost always the one now running, and saying so
        // is better than saying nothing.
        record.fw = running_fw.to_string();
    }
    if let Some(dump) = dump {
        record.dump = true;
        record.task = (!dump.task.is_empty()).then(|| dump.task.to_string());
        record.pc = dump.pc;
        record.ra = dump.ra;
        // mcause and mtval describe an exception. A watchdog reset has
        // none, and the dump then carries the stack fill pattern
        // (0xa5a5a5a5) there: leave them at 0 rather than report it.
        if record.reason == CrashReason::Panic {
            record.cause = dump.cause;
            record.mtval = dump.mtval;
        }
        record.image_sha = dump.image_sha.to_string();
    }
    record.boot_count = boot_count;
    record.normalise();
    Some(record)
}

/// The fields [`record_of_boot`] takes from an ESP-IDF coredump summary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DumpSummary<'a> {
    /// Name of the task that crashed.
    pub task: &'a str,
    /// Program counter.
    pub pc: u32,
    /// Return address.
    pub ra: u32,
    /// Exception cause.
    pub cause: u32,
    /// Faulting address.
    pub mtval: u32,
    /// First 16 hex digits of the crashed image's ELF SHA-256.
    pub image_sha: &'a str,
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::fmt::Write as _;

    #[test]
    fn a_panic_frame_round_trips_and_is_read_once() {
        let mut buf = [0u8; rtc::PANIC_SLOT];
        let mut w = rtc::PanicWriter::new(&mut buf);
        let _ = write!(w, "boom at src/x.rs:1:2");
        w.finish();
        assert_eq!(rtc::panic_message(&buf), Some("boom at src/x.rs:1:2"));
        rtc::clear(&mut buf);
        assert_eq!(rtc::panic_message(&buf), None);
    }

    #[test]
    fn random_rtc_contents_are_not_a_message() {
        let mut buf = [0xa5u8; rtc::PANIC_SLOT];
        assert_eq!(rtc::panic_message(&buf), None);
        // The right magic with the wrong CRC is still not a message.
        let mut good = [0u8; rtc::PANIC_SLOT];
        let mut w = rtc::PanicWriter::new(&mut good);
        let _ = write!(w, "boom");
        w.finish();
        buf.copy_from_slice(&good);
        buf[rtc::HEADER] = b'd';
        assert_eq!(rtc::panic_message(&buf), None);
    }

    #[test]
    fn a_long_panic_message_is_truncated_not_dropped() {
        let mut buf = [0u8; rtc::PANIC_SLOT];
        let mut w = rtc::PanicWriter::new(&mut buf);
        for _ in 0..100 {
            let _ = write!(w, "0123456789");
        }
        assert_eq!(w.len(), rtc::PANIC_PAYLOAD);
        w.finish();
        let message = rtc::panic_message(&buf).expect("a truncated message still validates");
        assert_eq!(message.len(), rtc::PANIC_PAYLOAD);
    }

    #[test]
    fn truncation_keeps_utf8_whole() {
        let mut buf = [0u8; rtc::HEADER + 5];
        let mut w = rtc::PanicWriter::new(&mut buf);
        // Four 3-byte characters into five bytes: one fits.
        let _ = write!(w, "\u{4e00}\u{4e8c}\u{4e09}\u{56db}");
        w.finish();
        assert_eq!(rtc::panic_message(&buf), Some("\u{4e00}"));
    }

    #[test]
    fn the_live_frame_carries_the_uptime_and_the_version() {
        let mut buf = [0u8; rtc::LIVE_SLOT];
        rtc::write_live(&mut buf, 4242, "0.1.0");
        assert_eq!(rtc::read_live(&buf), Some((4242, "0.1.0")));
        rtc::clear(&mut buf);
        assert_eq!(rtc::read_live(&buf), None);
    }

    #[test]
    fn a_planned_reset_writes_no_record() {
        // External: the reset pin, or a host opening the USB console
        // port, which resets the ESP32-C6 through USB Serial/JTAG.
        for reason in [BootReason::PowerOn, BootReason::Software, BootReason::External] {
            assert_eq!(CrashReason::of_boot(reason), None);
            assert!(record_of_boot(reason, None, None, None, "0.1.0", 3).is_none());
        }
    }

    #[test]
    fn a_watchdog_record_keeps_pc_and_ra_but_not_the_fill_pattern() {
        // Seen on the bench: a task watchdog dump has no exception, and
        // mcause / mtval read as the stack fill pattern.
        let record = record_of_boot(
            BootReason::TaskWatchdog,
            None,
            Some((13, "0.1.0")),
            Some(DumpSummary {
                task: "console",
                pc: 0x4208_f064,
                ra: 0x4209_549a,
                cause: 0xa5a5_a5a5,
                mtval: 0xa5a5_a5a5,
                image_sha: "6b58253b8a08a51a",
            }),
            "0.1.0",
            6,
        )
        .expect("a watchdog is unplanned");
        assert_eq!(record.pc, 0x4208_f064);
        assert_eq!(record.ra, 0x4209_549a);
        assert_eq!(record.cause, 0);
        assert_eq!(record.mtval, 0);
        assert_eq!(record.task.as_deref(), Some("console"));
    }

    #[test]
    fn a_crc_fed_in_pieces_is_the_crc_of_the_whole() {
        let data: alloc::vec::Vec<u8> = (0..3000u32).map(|i| (i * 7) as u8).collect();
        let mut crc = rtc::CRC32_INIT;
        for piece in data.chunks(1024) {
            crc = rtc::crc32_update(crc, piece);
        }
        assert_eq!(!crc, rtc::crc32(&[&data]));
        // The IEEE check value.
        assert_eq!(rtc::crc32(&[b"123456789"]), 0xcbf4_3926);
    }

    #[test]
    fn a_dump_the_previous_boot_already_saw_is_not_this_crash() {
        assert!(!dump_is_new(Some(0x1234_5678), 0x1234_5678));
        assert!(dump_is_new(Some(0x1234_5678), 0x9abc_def0));
        // Nothing stored yet: believe it, as before the check existed.
        assert!(dump_is_new(None, 0x1234_5678));
        // A watchdog whose dump is stale gets a record without one.
        let record = record_of_boot(
            BootReason::TaskWatchdog,
            None,
            Some((20, "0.1.0")),
            None,
            "0.1.0",
            76,
        )
        .expect("a watchdog is unplanned");
        assert!(!record.dump);
        assert_eq!(record.task, None);
        assert_eq!((record.pc, record.ra), (0, 0));
    }

    #[test]
    fn a_brownout_is_a_record_without_a_dump_or_a_panic() {
        let record = record_of_boot(
            BootReason::BrownOut,
            // A frame left over from an earlier panic must not be
            // attached to a brown-out.
            Some("boom"),
            None,
            None,
            "0.1.0",
            7,
        )
        .expect("a brown-out is unplanned");
        assert_eq!(record.reason, CrashReason::BrownOut);
        assert_eq!(record.panic, None);
        assert_eq!(record.task, None);
        assert!(!record.dump);
        assert_eq!(record.uptime_s, None);
        assert_eq!(record.fw, "0.1.0");
        assert_eq!(record.boot_count, 7);
        assert_eq!(record.event_what(), "crash");
    }

    #[test]
    fn a_panic_with_a_dump_carries_everything() {
        let record = record_of_boot(
            BootReason::Panic,
            Some("called `Option::unwrap()` on a `None` value at src/x.rs:9:1 [dispatch]"),
            Some((3600, "0.0.9")),
            Some(DumpSummary {
                task: "dispatch",
                pc: 0x4200_1234,
                ra: 0x4200_5678,
                cause: 7,
                mtval: 0x0000_0004,
                image_sha: "0123456789abcdef",
            }),
            "0.1.0",
            11,
        )
        .expect("a panic is unplanned");
        assert_eq!(record.reason, CrashReason::Panic);
        assert!(
            record
                .panic
                .as_deref()
                .is_some_and(|p| p.starts_with("called `Option::unwrap()`"))
        );
        assert_eq!(record.task.as_deref(), Some("dispatch"));
        assert_eq!(record.uptime_s, Some(3600));
        // The version that crashed, not the one now running.
        assert_eq!(record.fw, "0.0.9");
        assert!(record.dump);
        assert_eq!(record.event_what(), "coredump");
        assert_eq!(record.boot_unix, None);
    }

    #[test]
    fn counters_ack_and_clear() {
        let mut state = CrashState::default();
        assert!(!state.alarm());
        state.record(CrashRecord::new(CrashReason::Panic));
        state.record(CrashRecord::new(CrashReason::TaskWatchdog));
        assert_eq!((state.count, state.unacked), (2, 2));
        assert!(state.alarm());
        state.ack();
        assert_eq!((state.count, state.unacked), (2, 0));
        assert!(!state.alarm());
        assert!(state.last.is_some());
        state.record(CrashRecord::new(CrashReason::BrownOut));
        assert_eq!((state.count, state.unacked), (3, 1));
        state.clear();
        assert_eq!((state.count, state.unacked), (0, 0));
        assert_eq!(state.last, None);
        assert_eq!(state.regs(), CrashRegs::default());
    }

    #[test]
    fn the_record_encodes_and_decodes() {
        let mut state = CrashState::default();
        let mut record = CrashRecord::new(CrashReason::IntWatchdog);
        record.uptime_s = Some(60);
        record.boot_unix = Some(1_764_000_000);
        record.fw = String::from("0.1.0");
        state.record(record);
        let text = state.encode();
        assert_eq!(CrashState::decode(&text).as_ref(), Some(&state));
        // Nonsense in the namespace is no record, not a panic.
        assert_eq!(CrashState::decode("}{"), None);
        // A blob from another firmware keeps what it can.
        let partial = CrashState::decode(r#"{"count":4}"#).expect("a partial blob loads");
        assert_eq!((partial.count, partial.unacked, partial.last), (4, 0, None));
    }

    #[test]
    fn a_stored_panic_message_cannot_grow_without_bound() {
        let mut record = CrashRecord::new(CrashReason::Panic);
        record.panic = Some("x".repeat(PANIC_MAX * 3));
        let mut state = CrashState::default();
        state.record(record);
        assert_eq!(state.last.unwrap().panic.unwrap().len(), PANIC_MAX);
    }

    #[test]
    fn the_registers_saturate() {
        let state = CrashState {
            count: 100_000,
            unacked: 70_000,
            last: Some(CrashRecord::new(CrashReason::TaskWatchdog)),
        };
        assert_eq!(
            state.regs(),
            CrashRegs {
                unacked: 65_535,
                count: 65_535,
                reason: 2,
            }
        );
    }

    #[test]
    fn the_json_block_has_the_shape_the_page_reads() {
        let mut state = CrashState::default();
        assert_eq!(
            state.to_value(),
            serde_json::json!({"count": 0, "unacked": 0, "last": null})
        );
        let mut record = CrashRecord::new(CrashReason::Panic);
        record.panic = Some(String::from("boom"));
        record.task = Some(String::from("dispatch"));
        record.uptime_s = Some(10);
        record.fw = String::from("0.1.0");
        record.image_sha = String::from("0123456789abcdef");
        record.boot_count = 2;
        record.dump = true;
        state.record(record);
        assert_eq!(
            state.to_value(),
            serde_json::json!({
                "count": 1,
                "unacked": 1,
                "last": {
                    "reason": "panic",
                    "panic": "boom",
                    "task": "dispatch",
                    "pc": 0,
                    "ra": 0,
                    "cause": 0,
                    "mtval": 0,
                    "image_sha": "0123456789abcdef",
                    "fw": "0.1.0",
                    "uptime_s": 10,
                    "boot_unix": null,
                    "boot_count": 2,
                    "dump": true,
                },
            })
        );
    }

    #[test]
    fn the_reason_names_match_the_boot_reason_names() {
        for (boot, crash) in [
            (BootReason::Panic, CrashReason::Panic),
            (BootReason::TaskWatchdog, CrashReason::TaskWatchdog),
            (BootReason::IntWatchdog, CrashReason::IntWatchdog),
            (BootReason::BrownOut, CrashReason::BrownOut),
            (BootReason::Unknown, CrashReason::Unknown),
        ] {
            assert_eq!(CrashReason::of_boot(boot), Some(crash));
            assert_eq!(boot.as_str(), crash.as_str());
        }
        let codes: alloc::vec::Vec<u16> = [
            CrashReason::Panic,
            CrashReason::TaskWatchdog,
            CrashReason::IntWatchdog,
            CrashReason::BrownOut,
            CrashReason::Unknown,
        ]
        .iter()
        .map(|r| r.code())
        .collect();
        assert_eq!(codes, alloc::vec![1, 2, 3, 4, 5]);
    }
}
