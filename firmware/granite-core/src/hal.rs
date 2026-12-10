//! Hardware abstraction: the only surface the core uses to touch a board.
//!
//! Every trait here is synchronous and takes `&mut self`. There is no
//! `async` and no `async_trait`: the firmware drives the core from plain
//! FreeRTOS tasks, and the host tests drive it from a loop, so a blocking
//! call plus a monotonic clock is all the core needs. Nothing in this
//! module depends on ESP-IDF.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

/// Sentinel for "no reading" in a centi-degree temperature. Matches the
/// Modbus convention in the ADR (0x8000 in a signed 16-bit register).
pub const TEMP_MISSING: i16 = i16::MIN;

/// The two momentary switches wired per node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Switch {
    /// Power button.
    Pwr,
    /// Reset button.
    Rst,
}

impl Switch {
    /// Lowercase wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Switch::Pwr => "pwr",
            Switch::Rst => "rst",
        }
    }
}

impl fmt::Display for Switch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Anything a HAL implementation can fail with.
///
/// The variants are deliberately coarse: the core only has to tell a
/// transport error from "nothing there" and from a bad argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HalError {
    /// I2C / SPI / 1-wire transport error.
    Bus,
    /// Addressed device or probe is not on the bus.
    NotPresent,
    /// Argument out of range (bad node id, bad duration).
    OutOfRange,
    /// The operation did not complete in time.
    Timeout,
    /// Persistent storage failed (NVS read/write/erase).
    Storage,
    /// Anything else, with context for the log.
    Other(String),
}

impl fmt::Display for HalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HalError::Bus => f.write_str("bus error"),
            HalError::NotPresent => f.write_str("not present"),
            HalError::OutOfRange => f.write_str("out of range"),
            HalError::Timeout => f.write_str("timeout"),
            HalError::Storage => f.write_str("storage error"),
            HalError::Other(m) => write!(f, "{m}"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for HalError {}

/// Result of a HAL call.
pub type HalResult<T> = Result<T, HalError>;

/// The 4 dry-contact inputs.
///
/// On rev D they sit straight on MCU GPIOs (ADR 0004 decision 9): no
/// expander, so this is a plain trait with nothing behind it but four
/// pins.
pub trait DryInputs {
    /// Bit `n` (0-based) is input `n + 1`; true = contact closed.
    fn read_dry(&mut self) -> HalResult<u8>;
}

/// What a plane link transaction can fail with.
///
/// Deliberately coarse, the way [`HalError`] is: the plane client only
/// has to tell "nobody there" (an address with no plane, which is how
/// discovery reads absence) from "the link misbehaved" (retry), and a
/// caller that sized its buffer wrong is a bug, not a bus event. A bad
/// CRC or a short answer is **not** in here: those are
/// `granite_proto::FrameError`, raised by the frame check above this
/// trait, because the link only moves bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    /// The address was not acknowledged: no plane is strapped to it, or
    /// the plane is gone.
    Nak,
    /// Transport error on the link (arbitration, a stuck line, a
    /// peripheral fault).
    Bus,
    /// The plane did not answer, or did not finish answering, in time.
    Timeout,
    /// The caller's buffer cannot hold the answer.
    BufferTooSmall,
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LinkError::Nak => f.write_str("not acknowledged"),
            LinkError::Bus => f.write_str("link bus error"),
            LinkError::Timeout => f.write_str("link timeout"),
            LinkError::BufferTooSmall => f.write_str("answer buffer too small"),
        }
    }
}

#[cfg(feature = "std")]
impl std::error::Error for LinkError {}

/// The link to the planes: the isolated I2C bus of rev D (controller
/// ADR 0004 decision 5) or the CAN FD bus of the FD generation
/// (ADR 0005).
///
/// Bytes only: the framing, the CRC, the records and the retries are
/// `granite_proto` and the plane client's business (ADR 0003). An I2C
/// implementation does one transaction per call, with a repeated start
/// between the request and the read in [`Self::write_read`]; a CAN
/// implementation segments the same bytes (ADR 0005 decision 3) and
/// waits for the answer's segments.
pub trait PlaneLink {
    /// Write `req` to `addr`, then read the answer into `resp`, and
    /// report how many bytes came back.
    fn write_read(&mut self, addr: u8, req: &[u8], resp: &mut [u8]) -> Result<usize, LinkError>;

    /// [`Self::write_read`] to an address that may have no plane at
    /// all: the discovery scan. Silence there is the normal answer, not
    /// a fault, so a link that counts its timeouts counts this one
    /// apart. The default is a plain [`Self::write_read`], which is
    /// right for I2C, where an empty address NAKs at once.
    fn probe(&mut self, addr: u8, req: &[u8], resp: &mut [u8]) -> Result<usize, LinkError> {
        self.write_read(addr, req, resp)
    }

    /// Write one frame to `addr`. A write has no answer; its outcome is
    /// read back from STATUS.
    fn write(&mut self, addr: u8, frame: &[u8]) -> Result<(), LinkError>;

    /// Which planes have raised events since the last call: bit *n* is
    /// plane node *n* (ADR 0005 decision 6).
    ///
    /// On CAN a plane with unacknowledged events sends EVENT from its
    /// own node, so the mask names the planes to read STATUS of. On I2C
    /// there is no such frame: EXP_INT is the wired OR of every plane's,
    /// so an implementation answers 0xFF while the line is low (any
    /// plane may be the one) and 0 otherwise, and the client reads every
    /// plane as it did before.
    fn event_nodes(&mut self) -> u8;

    /// Send SYNC with `epoch` (ADR 0005 decision 7): the controller's
    /// keepalive, once per second, payload `epoch: u32` little endian.
    ///
    /// The default does nothing and reports success, which is what an
    /// I2C link does: the rev D bus has no broadcast and no standby
    /// controller to watch one.
    fn sync(&mut self, epoch: u32) -> Result<(), LinkError> {
        let _ = epoch;
        Ok(())
    }
}

/// A DS18B20 ROM id.
pub type RomId = u64;

/// Format a ROM id the way it appears in config and on the wire.
pub fn rom_id_hex(rom: RomId) -> String {
    use core::fmt::Write as _;
    let mut s = String::new();
    let _ = write!(s, "{rom:016x}");
    s
}

/// Where a DS18B20 most likely comes from, judged from its ROM id and a
/// scratchpad read after a conversion.
///
/// The tests are the two simplest of cpetrich/counterfeit_DS18B20 (the
/// survey of genuine and clone parts), using only standard commands:
///
/// - ROM: genuine Maxim / Analog Devices parts have ROM bytes 5 and 6
///   (0-based, byte 0 = family 0x28) equal to 0x00. Most clone families
///   do not.
/// - Scratchpad: genuine parts read 0xFF in byte 5 and 0x10 in byte 7,
///   and after a conversion byte 6 ("count remain") satisfies
///   `(byte0 + byte6) & 0x0F == 0`. Some clones keep byte 6 at 0x0C.
///
/// A failed test means a clone. Passing both does **not** prove a part
/// genuine: at least one clone family (A3 in the survey) passes both, so
/// the verdict says "passes", not "genuine".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeOrigin {
    /// Both tests pass. Most likely genuine, not proven.
    Passes,
    /// The ROM id fails the 0x00 test.
    CloneRom,
    /// The ROM passes, the scratchpad does not.
    CloneScratchpad,
}

impl ProbeOrigin {
    /// Short form for the console and the log.
    pub const fn as_str(self) -> &'static str {
        match self {
            ProbeOrigin::Passes => "passes",
            ProbeOrigin::CloneRom => "clone (rom)",
            ProbeOrigin::CloneScratchpad => "clone (scratchpad)",
        }
    }
}

/// Judge a probe; see [`ProbeOrigin`]. `pad` is the 9-byte scratchpad
/// (CRC already checked) read after a conversion.
pub fn probe_origin(rom: RomId, pad: &[u8; 9]) -> ProbeOrigin {
    let b = rom.to_le_bytes();
    if b[5] != 0 || b[6] != 0 {
        return ProbeOrigin::CloneRom;
    }
    let count_remain_ok = (pad[0].wrapping_add(pad[6])) & 0x0F == 0;
    if pad[5] != 0xFF || pad[7] != 0x10 || !count_remain_ok {
        return ProbeOrigin::CloneScratchpad;
    }
    ProbeOrigin::Passes
}

/// Parse a ROM id from its hex form.
pub fn rom_id_from_hex(s: &str) -> Option<RomId> {
    let t = s.trim().trim_start_matches("0x");
    if t.is_empty() || t.len() > 16 {
        return None;
    }
    RomId::from_str_radix(t, 16).ok()
}

/// The 1-wire probe bus.
pub trait Probes {
    /// Enumerate the ROM ids currently on the bus.
    fn scan(&mut self) -> HalResult<Vec<RomId>>;

    /// Read one probe, in centi-degrees Celsius.
    fn read(&mut self, rom: RomId) -> HalResult<i16>;
}

/// The on-board TMP1075.
pub trait BoardTemp {
    /// Board temperature in centi-degrees Celsius.
    fn read_centi_c(&mut self) -> HalResult<i16>;
}

/// The VIN divider on the ADC.
pub trait BusVoltage {
    /// Bus voltage in millivolts, divider and per-board trim applied.
    fn read_mv(&mut self) -> HalResult<u32>;
}

/// What the status LED should be doing. The ADR fixes the meanings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedPattern {
    /// Dark.
    Off,
    /// Solid on: a command is running on a plane.
    Busy,
    /// 1 Hz: healthy.
    Heartbeat,
    /// 4 Hz: an OTA image is pending validation.
    OtaPending,
    /// 0.25 Hz: no Ethernet link.
    NoLink,
    /// 2 Hz: a hardware fault is present (a plane that stopped
    /// answering, a node in fault).
    ///
    /// Not part of the four meanings ADR 0001 fixes for the plain status
    /// LED, and nothing in the shipped image selects it; it exists for
    /// the devboard RGB mirror (`rgb-led`), which needs a pattern to
    /// paint red.
    Fault,
}

/// The single status LED.
pub trait StatusLed {
    /// Set the pattern; the implementation owns the blinking.
    fn set(&mut self, pattern: LedPattern) -> HalResult<()>;
}

/// Monotonic time. Never wall clock: the core compares and subtracts.
pub trait Clock {
    /// Milliseconds since boot, monotonic, never decreasing.
    fn now_ms(&self) -> u64;
}

/// Namespaced blob storage (NVS on the board).
pub trait Persist {
    /// Read a blob, `None` if the key is absent.
    fn get(&mut self, namespace: &str, key: &str) -> HalResult<Option<Vec<u8>>>;

    /// Write a blob.
    fn set(&mut self, namespace: &str, key: &str, value: &[u8]) -> HalResult<()>;

    /// Remove a key; absent is not an error.
    fn remove(&mut self, namespace: &str, key: &str) -> HalResult<()>;

    /// Erase a whole namespace (factory reset keeps `factory`).
    fn erase_namespace(&mut self, namespace: &str) -> HalResult<()>;
}

/// Why the controller is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BootReason {
    /// Power applied.
    PowerOn,
    /// Software reset (reboot command, OTA).
    Software,
    /// Task watchdog.
    TaskWatchdog,
    /// Interrupt / RTC watchdog.
    IntWatchdog,
    /// Brown-out detector.
    BrownOut,
    /// Panic or exception, usually with a core dump.
    Panic,
    /// Reset from outside the firmware: the reset pin, the USB
    /// Serial/JTAG peripheral (a host opening the USB console port) or
    /// a JTAG debugger. Deliberate, so not a crash.
    External,
    /// Could not be determined.
    Unknown,
}

impl BootReason {
    /// Lowercase wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            BootReason::PowerOn => "power_on",
            BootReason::Software => "software",
            BootReason::TaskWatchdog => "task_watchdog",
            BootReason::IntWatchdog => "int_watchdog",
            BootReason::BrownOut => "brown_out",
            BootReason::Panic => "panic",
            BootReason::External => "external",
            BootReason::Unknown => "unknown",
        }
    }
}

impl fmt::Display for BootReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

// The sink a firmware image is streamed into is
// [`crate::api::OtaSink`]: it is part of the HTTP API's contract
// (begin / write / finish / abort), not of the hardware abstraction, and
// one public `OtaSink` is enough.

/// Restarting the controller.
pub trait Reboot {
    /// Ask for a restart. Implementations may return (the caller then
    /// stops touching hardware) or never return.
    fn request_reboot(&mut self) -> HalResult<()>;

    /// Why this boot happened.
    fn boot_reason(&self) -> BootReason;
}
