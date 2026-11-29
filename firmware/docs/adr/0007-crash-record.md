# ADR 0007: Controller crash record

Status: accepted, 2026-11-29

## Context

A submerged controller that crashes reboots by itself and carries on.
Today that leaves little behind (ADR 0001 component 27,
`granite-fw/src/platform/coredump.rs`):

- one `sys`/`coredump` MQTT event on the first broker session after the
  crash, not retained, lost when MQTT is not configured, the broker is
  down or nobody is subscribed at that moment;
- `boot_reason` in `status`, overwritten by the next reboot;
- the ELF dump at `GET /api/v1/coredump`, until the next crash.

A Rust panic ends in `abort()`, so the task, pc and ra of the summary
point into the abort path. The panic message and location, which name
the bug, only reach the USB serial console, which nobody reads in a
tank. There is no wall-clock time, no uptime before the crash, no
readable firmware version and no count, so a valid image that crashes
every few hours looks the same as one that crashed once.

The goal: after any unplanned restart, an operator can find out **why**
(panic message or exception, watchdog, brown-out), **what** (firmware
version and image hash, task) and **when** (time of the reboot, uptime
before it), from HTTP, the setup page, MQTT and Modbus, without USB and
without having been subscribed at the time, and can see whether it
keeps happening.

## Decision

A persistent crash record in NVS, filled at boot from the reset reason,
the ESP-IDF coredump summary and a panic message saved by a Rust panic
hook, exposed on every interface the controller has, and acknowledged
by an operator.

## Components

### 1. Panic hook (`granite-fw`)

- Installed first thing in `main`, chained before the existing hook
  (std's default hook still prints to the console).
- Formats `"<message> at <file>:<line>:<col>"` and the current thread
  name into a fixed 256-byte buffer in RTC no-init memory
  (`#[link_section = ".rtc_noinit"]` or the ESP-IDF
  `RTC_NOINIT_ATTR` equivalent), with a magic word and a CRC-32 so a
  power-on's random contents are never taken for a message. Truncate,
  never allocate: the hook may run with the heap exhausted.
- No flash writes in the hook.
- The next boot reads the buffer, validates magic and CRC, then clears
  the magic. A buffer that validates while the reset reason is not
  `panic` is ignored and cleared.

### 2. Crash record (`granite-core`, persisted by `granite-fw`)

Kept in NVS namespace `crash`, written once per boot that follows an
unplanned reset (`panic`, `task_wdt`, `int_wdt`, `brownout`, and
`unknown`):

| Field | Type | Meaning |
|---|---|---|
| `count` | u32 | Unplanned resets since the counter was last cleared. |
| `unacked` | u32 | Unplanned resets since the last acknowledgement. |
| `last.reason` | enum | `panic`, `task_wdt`, `int_wdt`, `brownout`, `unknown`. |
| `last.panic` | string, <= 256 | The panic hook's message, when there was one. |
| `last.task` | string | Crashed task from the coredump summary. |
| `last.pc`, `last.ra`, `last.cause`, `last.mtval` | u32 | From the coredump summary. |
| `last.image_sha` | 16 hex | Crashed image hash from the dump (the `key_id` of `GET /api/v1/firmware`). |
| `last.fw` | string | Firmware version of the image that crashed. |
| `last.uptime_s` | u32 | Uptime before the crash (see below). |
| `last.boot_unix` | u64 or null | Wall time of the reboot, filled in once SNTP has synced in this boot. |
| `last.boot_count` | u32 | Boot counter value of the boot that recorded it. |
| `last.dump` | bool | A coredump for this crash is in flash. A dump whose identity (CRC-32 over the image, stored in NVS at every boot) the previous boot already saw is an older crash's: not attached (bench finding, 2026-11-29). |

- **Uptime before the crash:** a second RTC no-init word that the
  firmware refreshes every 10 s with the uptime and the running
  version, so the next boot knows both even when no dump was written
  (brown-out, int watchdog). Its own magic and CRC.
- **Running version at crash time:** the RTC word above; after an OTA
  the crashed image may not be the one now running.
- Brown-outs get a record with no dump and no panic; it tells "power"
  apart from "bug".
- Planned resets (`poweron`, `software`: reboot, OTA, factory reset)
  write nothing.
- Writing the record must not block the boot path that keeps nodes
  alone (ADR 0001: a restart must never change node power). Do it on the
  task that already runs `coredump::init`, after the plane client is up
  or concurrently with it.
- `boot_unix` is patched into the stored record the first time SNTP
  syncs in that boot; if it never syncs it stays null.

### 3. HTTP

- `GET /api/v1/status` gains `"crash": {"count", "unacked", "last": {...}}`,
  `last` null when no record exists.
- `GET /api/v1/crash` returns the same block.
- `POST /api/v1/crash/ack` (admin) sets `unacked` to 0. `{"clear": true}`
  also zeroes `count` and drops `last`. Both are security-logged.
- `/id` stays as it is (unauthenticated, no crash detail).

### 4. Setup page

- Status page: a red banner while `unacked > 0`: reason, panic message
  or task/pc, firmware, when, uptime before, and links to download the
  coredump and to acknowledge.
- Firmware page: the record and `count`, with "clear the counter".

### 5. MQTT

- Retained topic `<base>/crash` with the same JSON as `GET /api/v1/crash`,
  published on every broker connect and after every change (new crash,
  ack, clear, `boot_unix` patch). A late subscriber sees it.
- The existing `sys`/`coredump` event stays, extended with the panic
  message and reason; it is also sent for brown-outs and dump-less
  watchdogs (`what` stays `coredump` when a dump exists, `crash`
  otherwise).
- Home Assistant discovery: a sensor "unplanned restarts" (`unacked`)
  and a problem binary sensor (`unacked > 0`).

### 6. Modbus

- Input register 17 `crash_unacked`, 18 `crash_count` (saturating at
  65535), 19 `last_reset_reason` (0 none, 1 panic, 2 task_wdt,
  3 int_wdt, 4 brownout, 5 unknown). Added without moving anything, so
  the map version stays 2.
- Fault word bit 10: set while `unacked > 0`.

### 7. Console

`crash` prints the record; `crash ack` and `crash clear` as over HTTP.

## Consequences

- One NVS write per unplanned reset, plus one for the SNTP patch:
  negligible wear even in a crash loop (bounded by the boot time).
- A crash loop is visible as a rising `unacked` even when each boot
  dies before MQTT connects; the record is written before the network
  comes up.
- RTC no-init memory survives panic, watchdog and software resets but
  not power loss or brown-out with RTC domain loss; the uptime word may
  then be missing, and the record says `uptime_s: null`.

## Verification

- Unit tests in `granite-core`: record encode/decode, ack/clear,
  JSON shapes, Modbus registers and bit 10.
- `granite-sim`: a scenario that injects a crash record at boot; the
  page banner, `/api/v1/crash`, the retained topic and the registers
  are checked against it.
- Bench: a console or debug-build-only command that panics on purpose
  (`crash test-panic`, compiled in only with a `crash-test` feature)
  and one that spins a task to trip the task watchdog; check the record
  after each from HTTP, MQTT and Modbus.
