//! The crash record on the board (ADR 0007).
//!
//! `granite_core::crash` owns the record, its JSON, the counters, the
//! Modbus values and the two RTC frame codecs; this module is the
//! ESP-IDF glue around it:
//!
//! 1. **The panic hook** ([`install_panic_hook`], installed first thing
//!    in `main`). It formats the panic payload, its location and the
//!    FreeRTOS task name into the panic frame in RTC no-init memory and
//!    chains to the hook that was installed before it, so std's default
//!    still prints to the console. It allocates nothing and writes no
//!    flash: a panic that got here because the heap is gone must still
//!    leave its message behind.
//! 2. **The live frame** ([`heartbeat`], every 10 s). The uptime and
//!    the running version, so the next boot knows how long the crashed
//!    image had been up and which version it was - even when no dump
//!    was written (brown-out, interrupt watchdog).
//! 3. **The record** ([`init`]). The boot reads both frames, clears
//!    them, and - when this boot follows an unplanned reset - builds a
//!    [`CrashRecord`] from the reset reason, the panic frame, the live
//!    frame and the coredump summary, bumps the counters and writes the
//!    whole thing to the `crash` NVS namespace.
//! 4. **The exposure**. [`state`] is what `GET /api/v1/status`,
//!    `GET /api/v1/crash` and the console read; [`payload`] is the
//!    retained `<base>/crash` topic; [`ack`] is the acknowledgement;
//!    [`report`] publishes the `sys` event on the first broker session;
//!    [`patch_boot_unix`] fills the wall time in once SNTP has synced.
//!
//! ### Why RTC no-init memory, and what it is worth
//!
//! `.rtc_noinit` is a `NOLOAD` section the startup code never touches,
//! in LP RAM on the ESP32-C6 (ESP-IDF v5.5
//! `components/esp_system/ld/esp32c6/sections.ld.in`, and
//! `RTC_NOINIT_ATTR` in `esp_attr.h`: "Any variable marked with this
//! attribute will keep its value after restart or during a deep sleep /
//! wake cycle"). ESP-IDF's own `test_reset_reason` test asserts exactly
//! that across software, panic, task-watchdog and interrupt-watchdog
//! resets, which are the resets this module cares about. A power cycle
//! or a brown-out deep enough to drop the RTC domain loses it, and then
//! the record says `uptime_s: null` - which is itself information.
//!
//! Both frames carry a magic word and a CRC-32, so a cold LP RAM full
//! of random bytes is never read as a message
//! (`granite_core::crash::rtc`).
//!
//! ### Writes
//!
//! One NVS write per unplanned reset, one more when SNTP patches the
//! wall time in, one per acknowledgement, and one small boot counter
//! bump per boot. The record is written from a short-lived task, not
//! from the boot path: a restart must never wait on flash to keep the
//! nodes alone (ADR 0001).

use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use esp_idf_svc::nvs::{EspDefaultNvsPartition, EspNvs, NvsDefault};
use granite_core::crash::{CrashRecord, CrashState, rtc};
use granite_core::hal::BootReason;
use granite_core::modbus_map::crash_faults;
use granite_core::msg::{Event, sys_event};

/// NVS namespace of the crash record.
///
/// It survives a factory reset, like the OTA rollback record in the
/// `ota` namespace ([`super::store::Store::wipe`] erases `cfg`, `stage`
/// and `secrets` only): how often this board has crashed is a property
/// of the board, not of its configuration. `crash clear` is how it is
/// dropped on purpose.
pub const NAMESPACE: &str = "crash";
/// Key holding the serialised [`CrashState`].
const RECORD_KEY: &str = "rec";
/// Key holding the boot counter.
const BOOTS_KEY: &str = "boots";

/// Identity of the coredump the last boot saw in flash
/// ([`super::coredump::identity`]), so a reset that wrote no dump of its
/// own is not handed an older one.
const DUMP_SEEN_KEY: &str = "dumpseen";
/// Longest stored record this module reads back. The panic message is
/// capped at 256 bytes by `granite_core::crash`, so a valid blob is
/// well under this.
const BLOB_MAX: usize = 1024;
/// Stack of the one-shot task that writes the record.
const TASK_STACK: usize = 6144;

/// A 4-aligned byte buffer in RTC no-init memory.
///
/// The initialiser is not an initialisation: `.rtc_noinit` is `NOLOAD`,
/// so nothing is copied into it at boot and whatever the last run left
/// is still there.
#[repr(C, align(4))]
struct RtcSlot<const N: usize>([u8; N]);

#[unsafe(link_section = ".rtc_noinit")]
static mut PANIC_FRAME: RtcSlot<{ rtc::PANIC_SLOT }> = RtcSlot([0; rtc::PANIC_SLOT]);

#[unsafe(link_section = ".rtc_noinit")]
static mut LIVE_FRAME: RtcSlot<{ rtc::LIVE_SLOT }> = RtcSlot([0; rtc::LIVE_SLOT]);

/// Run `f` on the panic frame.
///
/// The frame has exactly two users and they cannot overlap: the boot
/// reads it before any other task exists, and the panic hook writes it
/// while the thread that called it is on its way to `abort()`. A second
/// panic inside the hook aborts immediately (std's double-panic
/// guard), so there is no concurrent writer to alias with.
fn with_panic_frame<R>(f: impl FnOnce(&mut [u8]) -> R) -> R {
    // SAFETY: see above. The slice is the struct's only field, at
    // offset 0 (`repr(C)`), and it does not escape the closure.
    let frame = unsafe {
        core::slice::from_raw_parts_mut((&raw mut PANIC_FRAME).cast::<u8>(), rtc::PANIC_SLOT)
    };
    f(frame)
}

/// Run `f` on the live frame. Written by the heartbeat task only, read
/// by the boot before that task exists.
fn with_live_frame<R>(f: impl FnOnce(&mut [u8]) -> R) -> R {
    // SAFETY: as above.
    let frame = unsafe {
        core::slice::from_raw_parts_mut((&raw mut LIVE_FRAME).cast::<u8>(), rtc::LIVE_SLOT)
    };
    f(frame)
}

/// The record as it stands, shared by every reader.
static STATE: Mutex<Option<CrashState>> = Mutex::new(None);
/// The NVS partition, parked by [`init`].
static NVS: Mutex<Option<EspDefaultNvsPartition>> = Mutex::new(None);
/// The event waiting for the first broker session.
static PENDING: Mutex<Option<Event>> = Mutex::new(None);
/// Where that event goes.
static EVENTS: Mutex<Option<Sender<Event>>> = Mutex::new(None);
/// Set whenever the record changed, so the MQTT worker republishes the
/// retained topic.
static DIRTY: AtomicBool = AtomicBool::new(false);
/// Modbus fault word, so bit 10 can be raised and dropped the moment
/// the record changes rather than on the next poll.
static FAULTS: Mutex<Option<Arc<AtomicU16>>> = Mutex::new(None);
/// This boot's counter value, for the record and the console.
static BOOT_COUNT: AtomicU32 = AtomicU32::new(0);

// ---------------------------------------------------------------------
// The panic hook
// ---------------------------------------------------------------------

/// Install the panic hook (ADR 0007 component 1).
///
/// Call this before anything that can panic. The hook that was there
/// before - std's default, which prints the message and the location to
/// the console - is kept and called after the frame is written, so the
/// USB console behaviour does not change.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write_panic_frame(info);
        previous(info);
    }));
}

/// Put `"<message> at <file>:<line>:<col> [<task>]"` into the panic
/// frame. Allocates nothing: the heap may be exactly what went.
fn write_panic_frame(info: &std::panic::PanicHookInfo<'_>) {
    use core::fmt::Write as _;

    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("panic with a payload this hook cannot print");
    with_panic_frame(|frame| {
        let mut out = rtc::PanicWriter::new(frame);
        let _ = out.write_str(message);
        if let Some(at) = info.location() {
            let _ = write!(out, " at {}:{}:{}", at.file(), at.line(), at.column());
        }
        if let Some(task) = task_name() {
            let _ = write!(out, " [{task}]");
        }
        out.finish();
    });
}

/// The running FreeRTOS task's name.
///
/// `pcTaskGetName(NULL)` is a pointer into the task's own TCB: no
/// allocation, which is why it is used here instead of
/// `std::thread::current()` (that one can allocate a `Thread` for a
/// task std did not spawn).
fn task_name() -> Option<&'static str> {
    let raw = unsafe { esp_idf_svc::sys::pcTaskGetName(core::ptr::null_mut()) };
    if raw.is_null() {
        return None;
    }
    // SAFETY: a NUL-terminated string in the TCB, valid as long as the
    // task is, which is as long as this hook runs.
    unsafe { core::ffi::CStr::from_ptr(raw) }.to_str().ok()
}

// ---------------------------------------------------------------------
// Boot
// ---------------------------------------------------------------------

/// Read the RTC frames, then write this boot's record if there is one.
///
/// `reason` is this boot's reset reason, `report` is
/// `sys.coredump_report` (with it false nothing is published; the
/// record is still written and still served over HTTP), and `events` is
/// the bus the `sys` event goes to on the first broker session.
///
/// The frames are parsed on the caller's task, which costs microseconds
/// and has to happen before the heartbeat overwrites the live frame.
/// The NVS part runs on a one-shot task of its own, so the boot path
/// never waits for flash.
pub fn init(
    reason: BootReason,
    fw: &str,
    report: bool,
    partition: EspDefaultNvsPartition,
    events: Option<Sender<Event>>,
) {
    if let Ok(mut guard) = NVS.lock() {
        *guard = Some(partition);
    }
    if let Ok(mut guard) = EVENTS.lock() {
        *guard = events;
    }

    // The panic frame is only believed when this boot follows a panic:
    // a frame left over from an older crash must not be attached to a
    // watchdog reset. Either way it is cleared, so it is read once.
    let panic = with_panic_frame(|frame| {
        let message = rtc::panic_message(frame).map(String::from);
        rtc::clear(frame);
        message
    });
    let live = with_live_frame(|frame| {
        let value = rtc::read_live(frame).map(|(uptime, fw)| (uptime, String::from(fw)));
        rtc::clear(frame);
        value
    });
    if let Some(message) = panic.as_deref() {
        // On the console of the board that is coming back up this is
        // the line that names the bug.
        log::error!("panic of the previous boot: {message}");
    }

    let fw = String::from(fw);
    let unplanned = granite_core::crash::CrashReason::of_boot(reason).is_some();
    let spawned = super::spawn(c"crash", TASK_STACK, move || {
        let boots = bump_boot_counter();
        let mut state = load().unwrap_or_default();
        let dump_now = super::coredump::identity();
        let dump_seen = dump_seen();
        let dump_new = dump_now
            .is_some_and(|now| granite_core::crash::dump_is_new(dump_seen, now));
        if let Some(now) = dump_now
            && dump_seen != Some(now)
        {
            store_dump_seen(now);
        }
        if unplanned {
            let summary = if coredump_wanted(reason) && dump_new {
                super::coredump::summary()
            } else {
                if coredump_wanted(reason) && dump_now.is_some() {
                    log::warn!(
                        "coredump: the dump in flash is from an earlier crash; this \
                         {reason} left none, so the record carries no task or pc"
                    );
                }
                None
            };
            let record = granite_core::crash::record_of_boot(
                reason,
                panic.as_deref(),
                live.as_ref().map(|(up, fw)| (*up, fw.as_str())),
                summary.as_ref().map(super::coredump::Summary::as_dump),
                &fw,
                boots,
            );
            if let Some(record) = record {
                log::error!("crash record: {}", record.summary());
                state.record(record.clone());
                if let Err(e) = save(&state) {
                    log::error!("the crash record could not be stored: {e}");
                }
                park_event(&record, report);
            }
        } else if state.alarm() {
            log::warn!(
                "{} unacknowledged unplanned restarts on the record; the last one: {}",
                state.unacked,
                state
                    .last
                    .as_ref()
                    .map(CrashRecord::summary)
                    .unwrap_or_default()
            );
        }
        publish(state);
    });
    if let Err(e) = spawned {
        log::error!("the crash record task did not start: {e}");
    }
}

/// True when the dump in flash belongs to this boot's crash. A
/// brown-out or an interrupt watchdog writes no dump, and an older dump
/// must not be stapled onto a crash it is not from.
fn coredump_wanted(reason: BootReason) -> bool {
    matches!(
        reason,
        BootReason::Panic | BootReason::TaskWatchdog | BootReason::IntWatchdog
    )
}

/// Park the `sys` event for the first broker session.
///
/// `what` is `coredump` while a dump exists and `crash` otherwise (ADR
/// 0007 component 5), so a reader that only knew the old event still
/// sees it.
fn park_event(record: &CrashRecord, report: bool) {
    if !report {
        log::warn!(
            "sys.coredump_report is false, so no crash event is published; the record is at \
             GET /api/v1/crash"
        );
        return;
    }
    let event = sys_event(
        super::now_ms(),
        record.event_what(),
        Some(record.summary()),
    );
    if let Ok(mut guard) = PENDING.lock() {
        *guard = Some(event);
    }
}

/// First broker session after a crash: publish the event, once.
pub fn report() {
    let pending = match PENDING.lock() {
        Ok(mut guard) => guard.take(),
        Err(_) => return,
    };
    let Some(event) = pending else {
        return;
    };
    if let Ok(guard) = EVENTS.lock()
        && let Some(tx) = guard.as_ref()
    {
        let _ = tx.send(event);
    }
}

// ---------------------------------------------------------------------
// The live frame
// ---------------------------------------------------------------------

/// Refresh the live frame: the uptime and the running version, for the
/// boot that follows a crash. Called from the heartbeat (every 10 s).
pub fn heartbeat() {
    let uptime_s = (super::now_ms() / 1000) as u32;
    with_live_frame(|frame| rtc::write_live(frame, uptime_s, super::FW_VERSION));
}

// ---------------------------------------------------------------------
// Reading and acknowledging
// ---------------------------------------------------------------------

/// Hand this module the Modbus fault word, so bit 10 follows the record
/// without waiting for a poll.
pub fn set_fault_word(faults: Arc<AtomicU16>) {
    let bits = crash_faults(&state());
    faults.fetch_or(bits, Ordering::Relaxed);
    if bits == 0 {
        faults.fetch_and(!granite_core::modbus_map::fault_bits::CRASH_UNACKED, Ordering::Relaxed);
    }
    if let Ok(mut guard) = FAULTS.lock() {
        *guard = Some(faults);
    }
}

/// The record, as every reader sees it.
pub fn state() -> CrashState {
    STATE
        .lock()
        .ok()
        .and_then(|guard| guard.clone())
        .unwrap_or_default()
}

/// The payload of the retained `<base>/crash` topic.
pub fn payload() -> String {
    state().to_json()
}

/// Input registers 17, 18 and 19 for one Modbus frame.
///
/// Separate from [`state`] because the Modbus server asks per frame:
/// this clones nothing (the three values are a `Copy` struct), so a
/// polling PLC does not allocate a panic message on every read.
pub fn regs() -> granite_core::crash::CrashRegs {
    STATE
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().map(CrashState::regs))
        .unwrap_or_default()
}

/// True once since the record last changed: what makes the MQTT worker
/// republish the retained topic.
pub fn take_dirty() -> bool {
    DIRTY.swap(false, Ordering::Relaxed)
}

/// This boot's counter value.
pub fn boot_count() -> u32 {
    BOOT_COUNT.load(Ordering::Relaxed)
}

/// Acknowledge the record: `unacked` to zero, `clear` also zeroes the
/// total and drops the record. Persisted, and the retained topic and
/// fault bit 10 follow.
pub fn ack(clear: bool) -> CrashState {
    let mut state = state();
    if clear {
        state.clear();
    } else {
        state.ack();
    }
    if let Err(e) = save(&state) {
        log::error!("the acknowledged crash record could not be stored: {e}");
    }
    log::warn!(
        "crash record {}: {} unplanned restarts, {} unacknowledged",
        if clear { "cleared" } else { "acknowledged" },
        state.count,
        state.unacked
    );
    publish(state.clone());
    state
}

/// The wall time of this boot, the first time SNTP syncs in it (ADR
/// 0007 component 2).
///
/// Does nothing when there is no record, when it already has a time, or
/// when the clock is not plausible - and, importantly, nothing when the
/// record is not **this** boot's: a record from an earlier boot that
/// never synced keeps its null rather than being stamped with a time it
/// did not happen at.
pub fn patch_boot_unix() {
    let uptime_s = u64::from((super::now_ms() / 1000) as u32);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if now <= uptime_s {
        return;
    }
    let boots = boot_count();
    let mut state = state();
    let Some(last) = state.last.as_mut() else {
        return;
    };
    if last.boot_unix.is_some() || boots == 0 || last.boot_count != boots {
        return;
    }
    last.boot_unix = Some(now - uptime_s);
    if let Err(e) = save(&state) {
        log::error!("the crash record's boot time could not be stored: {e}");
    }
    log::info!(
        "crash record: the last unplanned restart was at unix {}",
        now - uptime_s
    );
    publish(state);
}

/// Make `state` what every reader sees, and bring the retained topic
/// and fault bit 10 in line with it.
fn publish(state: CrashState) {
    let bits = crash_faults(&state);
    if let Ok(mut guard) = STATE.lock() {
        *guard = Some(state);
    }
    if let Ok(guard) = FAULTS.lock()
        && let Some(faults) = guard.as_ref()
    {
        faults.fetch_or(bits, Ordering::Relaxed);
        if bits == 0 {
            faults.fetch_and(
                !granite_core::modbus_map::fault_bits::CRASH_UNACKED,
                Ordering::Relaxed,
            );
        }
    }
    DIRTY.store(true, Ordering::Relaxed);
}

// ---------------------------------------------------------------------
// NVS
// ---------------------------------------------------------------------

fn nvs() -> Option<EspNvs<NvsDefault>> {
    let partition = NVS.lock().ok()?.clone()?;
    match EspNvs::new(partition, NAMESPACE, true) {
        Ok(nvs) => Some(nvs),
        Err(e) => {
            log::warn!("crash: the {NAMESPACE} namespace is unavailable: {e}");
            None
        }
    }
}

/// The stored record, or `None` when there is none (or it did not
/// parse, which is logged and then treated as none: a boot must not
/// fail over a diagnostic).
fn load() -> Option<CrashState> {
    let nvs = nvs()?;
    let mut buf = [0u8; BLOB_MAX];
    let text = match nvs.get_str(RECORD_KEY, &mut buf) {
        Ok(value) => value?,
        Err(e) => {
            log::warn!("crash: reading {NAMESPACE}/{RECORD_KEY} failed: {e}");
            return None;
        }
    };
    match CrashState::decode(text) {
        Some(state) => Some(state),
        None => {
            log::warn!("crash: the stored record did not parse; starting a new one");
            None
        }
    }
}

fn save(state: &CrashState) -> Result<(), String> {
    let nvs = nvs().ok_or_else(|| String::from("no nvs"))?;
    nvs.set_str(RECORD_KEY, &state.encode())
        .map_err(|e| e.to_string())
}

/// The dump identity the previous boot stored, if any.
fn dump_seen() -> Option<u32> {
    nvs()?.get_u32(DUMP_SEEN_KEY).ok().flatten()
}

fn store_dump_seen(identity: u32) {
    let Some(nvs) = nvs() else {
        return;
    };
    if let Err(e) = nvs.set_u32(DUMP_SEEN_KEY, identity) {
        log::warn!("crash: the coredump identity could not be stored: {e}");
    }
}

/// One more boot. The counter is what [`CrashRecord::boot_count`] says,
/// so two records can be told apart and matched against the log.
fn bump_boot_counter() -> u32 {
    let Some(nvs) = nvs() else {
        return 0;
    };
    let next = nvs.get_u32(BOOTS_KEY).ok().flatten().unwrap_or(0) + 1;
    if let Err(e) = nvs.set_u32(BOOTS_KEY, next) {
        log::warn!("crash: the boot counter could not be stored: {e}");
    }
    BOOT_COUNT.store(next, Ordering::Relaxed);
    next
}

// ---------------------------------------------------------------------
// The bench commands (`crash-test`)
// ---------------------------------------------------------------------

/// Panic on purpose, to check that the record comes back with the
/// message and the task in it.
///
/// Only compiled with the `crash-test` feature, which no shipped image
/// has: the console command does not exist otherwise (ADR 0007
/// "Verification").
#[cfg(feature = "crash-test")]
pub fn test_panic() -> ! {
    log::error!("crash-test: panicking on purpose");
    panic!("crash-test: a deliberate panic from the console");
}

/// Spin with interrupts on and never feed the task watchdog, so the
/// watchdog resets the board: the dump-less-ish case the record has to
/// cover too.
#[cfg(feature = "crash-test")]
pub fn test_watchdog() -> ! {
    log::error!("crash-test: spinning without feeding the task watchdog");
    loop {
        core::hint::spin_loop();
    }
}
