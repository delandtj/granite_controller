//! Interactive console on USB Serial/JTAG (ADR 0001 component 12).
//!
//! UART0 carries the 1-wire probe bus, so the console lives on the USB-C
//! connector (`CONFIG_ESP_CONSOLE_USB_SERIAL_JTAG=y`). Physical access is
//! full access: the console is not a network path and it asks for no
//! password.
//!
//! Reading is done through the `usb_serial_jtag` driver rather than
//! `stdin`: the VFS path is non-blocking by default and its line-ending
//! translation differs per terminal, which makes a line editor unreliable.
//! `esp_vfs_usb_serial_jtag_use_driver` points the write side at the same
//! driver so log output and console replies cannot interleave mid-byte.
//!
//! The thread holds no locks between commands: everything it needs is
//! behind the shared handles in [`super::Platform`].

use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;

use esp_idf_svc::sys::{
    esp, esp_get_free_heap_size, esp_get_minimum_free_heap_size,
    esp_vfs_usb_serial_jtag_use_driver, usb_serial_jtag_driver_config_t,
    usb_serial_jtag_driver_install, usb_serial_jtag_is_driver_installed,
};

use super::Platform;
use crate::hw::ext_i2c::EXT_BUS_HZ;
use crate::hw::i2c::I2cBus;

/// The external bus (J8 / J9, GPIO6 / GPIO7) for the `i2c` command; set
/// by `main` once the hardware layer is up, absent if it never came up.
static EXT_BUS: OnceLock<I2cBus> = OnceLock::new();

/// Hand the console its handle on the external bus. The driver
/// serialises transfers, so sharing it with the hardware layer is safe.
pub fn set_ext_bus(bus: I2cBus) {
    let _ = EXT_BUS.set(bus);
}

/// Receive buffer the driver keeps. One command line is far shorter.
const RX_BUFFER: u32 = 1024;
/// Transmit buffer. Log lines go through here once `use_driver` is on.
const TX_BUFFER: u32 = 2048;
/// Longest accepted line. Longer input is dropped with a message, so a
/// paste of a PEM does not run the heap out.
const MAX_LINE: usize = 512;
/// How long a read waits before the loop checks for a shutdown.
const READ_TICK: Duration = Duration::from_millis(200);
/// Console thread stack: the commands format a few strings, nothing deep.
const STACK: usize = 6144;

const BANNER: &str = "granite console; type `help`";

const HELP: &str = "\
commands:
  id                    device id, mac, firmware, cert fingerprint
  status                net, ota slot and state, uptime, free heap
  net                   network detail
  set-password <pw>     set the admin password (first setup or reset)
  recovery-token        print the per-device recovery token again
  fleet-key             fleet recovery key fingerprint
  factory-reset CONFIRM erase config and secrets, keep factory, reboot
  ota-mark-valid        confirm the running image
  reboot                restart through the planned-reboot path
  crash                 the crash record: why the last unplanned restart
  crash ack             mark it seen (clears the page banner, fault 10)
  crash clear           zero the counter and drop the record
  log [n]               last n lines of the log ring (default 40)
  stacks                per-task stack headroom, worst first
  link                  plane link: kind, frames, errors, bus state
  probes                1-wire probes: rom id, name, reading, clone check
  probes scan           walk the bus again, then show the fresh reading
  i2c scan              addresses answering on the external bus (J8/J9)
  i2c read <a> <n>      read n bytes from address a
  i2c rreg <a> <r> <n>  write register r, read n bytes back
  i2c write <a> <b>...  write bytes (a register write is <r> <value>...)
                        numbers are hex with 0x or decimal
  help                  this list";

/// The two commands that break the board on purpose. Only in a
/// `crash-test` build (ADR 0007 "Verification"), never in a shipped
/// image.
#[cfg(feature = "crash-test")]
const CRASH_TEST_HELP: &str = "\
crash-test build, also:
  crash test-panic      panic on purpose
  crash test-wdt        spin a task until the task watchdog resets";

/// Start the console thread.
pub fn start(platform: Arc<Platform>) {
    if let Err(e) = install_driver() {
        log::error!("console: usb serial/jtag driver could not be installed ({e}); no console");
        return;
    }
    let spawned = super::spawn(c"console", STACK, move || run(platform));
    if let Err(e) = spawned {
        log::error!("console thread could not start: {e}");
    }
}

fn install_driver() -> Result<(), esp_idf_svc::sys::EspError> {
    if unsafe { usb_serial_jtag_is_driver_installed() } {
        return Ok(());
    }
    let mut conf = usb_serial_jtag_driver_config_t {
        tx_buffer_size: TX_BUFFER,
        rx_buffer_size: RX_BUFFER,
    };
    unsafe { esp!(usb_serial_jtag_driver_install(&mut conf))? };
    // Point printf/stdout at the driver too, so log output and console
    // replies share one path.
    unsafe { esp_vfs_usb_serial_jtag_use_driver() };
    Ok(())
}

fn run(platform: Arc<Platform>) {
    say(BANNER);
    say("");
    prompt();

    let mut line = String::new();
    let mut buf = [0u8; 64];
    loop {
        let n = read(&mut buf);
        for &byte in &buf[..n] {
            match byte {
                b'\r' | b'\n' => {
                    println!();
                    let input = line.trim().to_string();
                    line.clear();
                    if !input.is_empty() {
                        handle(&platform, &input);
                    }
                    prompt();
                }
                0x08 | 0x7f => {
                    if line.pop().is_some() {
                        // Erase the character on the terminal too.
                        print!("\x08 \x08");
                        flush();
                    }
                }
                0x03 => {
                    line.clear();
                    say("");
                    prompt();
                }
                // Printable, and the line still has room. A longer paste
                // than MAX_LINE is dropped silently rather than allowed to
                // grow the heap.
                b if (b.is_ascii_graphic() || b == b' ') && line.len() < MAX_LINE => {
                    line.push(b as char);
                    print!("{}", b as char);
                    flush();
                }
                _ => {}
            }
        }
    }
}

fn read(buf: &mut [u8]) -> usize {
    let ticks = (READ_TICK.as_millis() as u32).div_ceil(10).max(1);
    let n = unsafe {
        esp_idf_svc::sys::usb_serial_jtag_read_bytes(
            buf.as_mut_ptr().cast(),
            buf.len() as u32,
            ticks,
        )
    };
    if n <= 0 { 0 } else { n as usize }
}

/// One console line. Only `\n`: the USB Serial/JTAG VFS turns it into
/// CRLF, and writing `\r\n` here would put two CRs on the wire.
/// `i2c ...` on the external bus: a bench tool for add-on boards.
fn cmd_i2c(args: &str) {
    let Some(bus) = EXT_BUS.get() else {
        say("err: the external bus is not up");
        return;
    };
    let mut words = args.split_whitespace();
    let sub = words.next().unwrap_or("");
    let nums: Result<Vec<u8>, String> = words.map(parse_u8).collect();
    let nums = match nums {
        Ok(n) => n,
        Err(e) => return say(&format!("err: {e}")),
    };
    let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(" ");
    let dev = |addr: u8| {
        if !(0x08..=0x77).contains(&addr) {
            return Err(format!("address 0x{addr:02x} is outside 0x08..0x77"));
        }
        bus.device(addr, EXT_BUS_HZ).map_err(|e| format!("attach 0x{addr:02x}: {e}"))
    };
    let result: Result<String, String> = match (sub, nums.as_slice()) {
        ("scan", []) => {
            let found = bus.scan();
            Ok(if found.is_empty() {
                "no device answered".to_string()
            } else {
                found.iter().map(|a| format!("0x{a:02x}")).collect::<Vec<_>>().join(" ")
            })
        }
        ("read", [addr, n]) if *n > 0 && *n <= 32 => dev(*addr).and_then(|d| {
            let mut buf = vec![0u8; usize::from(*n)];
            d.read(&mut buf).map_err(|e| e.to_string())?;
            Ok(hex(&buf))
        }),
        ("rreg", [addr, reg, n]) if *n > 0 && *n <= 32 => dev(*addr).and_then(|d| {
            let mut buf = vec![0u8; usize::from(*n)];
            d.write_read(&[*reg], &mut buf).map_err(|e| e.to_string())?;
            Ok(hex(&buf))
        }),
        ("write", [addr, bytes @ ..]) if !bytes.is_empty() => dev(*addr).and_then(|d| {
            d.write(bytes).map_err(|e| e.to_string())?;
            Ok(format!("wrote {}", hex(bytes)))
        }),
        _ => Err("usage: i2c scan | read <a> <n> | rreg <a> <r> <n> | write <a> <b>... (n 1..32)".into()),
    };
    match result {
        Ok(text) => say(&format!("ok: {text}")),
        Err(e) => say(&format!("err: {e}")),
    }
}

/// `0x2a` or `42`.
fn parse_u8(word: &str) -> Result<u8, String> {
    let parsed = match word.strip_prefix("0x").or_else(|| word.strip_prefix("0X")) {
        Some(h) => u8::from_str_radix(h, 16),
        None => word.parse(),
    };
    parsed.map_err(|_| format!("`{word}` is not a byte"))
}

fn say(text: &str) {
    println!("{text}");
    flush();
}

fn prompt() {
    print!("granite> ");
    flush();
}

fn flush() {
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
}

fn handle(platform: &Platform, input: &str) {
    let mut parts = input.split_whitespace();
    let Some(cmd) = parts.next() else {
        return;
    };
    let rest = input[cmd.len()..].trim();

    match cmd {
        "help" | "?" => {
            say(HELP);
            #[cfg(feature = "crash-test")]
            say(CRASH_TEST_HELP);
        }
        "id" => cmd_id(platform),
        "status" => cmd_status(platform),
        "net" => cmd_net(platform),
        "recovery-token" => cmd_recovery_token(platform),
        "fleet-key" => cmd_fleet_key(platform),
        "set-password" => cmd_set_password(platform, rest),
        "factory-reset" => cmd_factory_reset(platform, rest),
        "ota-mark-valid" => match super::ota::mark_valid() {
            Ok(()) => say("ok: running image marked valid"),
            Err(e) => say(&format!("err: {e}")),
        },
        "reboot" => {
            say("ok: rebooting");
            thread::sleep(Duration::from_millis(200));
            super::planned_reboot("console");
        }
        "crash" => cmd_crash(rest),
        "log" => {
            let n: usize = rest.parse().unwrap_or(40);
            for line in super::logring::tail(n) {
                say(&line);
            }
            say(&format!("-- {} lines kept", super::logring::len()));
        }
        "stacks" => {
            for line in super::tasks::lines() {
                say(&line);
            }
        }
        // The plane link's own counters (ADR 0005 decision 8 keeps the
        // controller's CAN errors "in its diagnostics"; this is them).
        "link" => {
            for line in crate::hw::link_lines() {
                say(&line);
            }
        }
        "i2c" => cmd_i2c(rest),
        "probes" => cmd_probes(platform, rest),
        other => say(&format!("err: unknown command `{other}`; try `help`")),
    }
}

/// How long `probes scan` waits for the sense task's fresh reading: one
/// sense tick, the scan, and up to 750 ms of conversion per probe.
const PROBE_SCAN_WAIT: Duration = Duration::from_secs(10);

/// `probes` and `probes scan`.
///
/// The console never touches the 1-wire bus: the sense task owns it (its
/// timing does not survive two users). `probes` prints the sense task's
/// last snapshot; `probes scan` raises the same flag as the `probe_scan`
/// command and waits until a reading newer than the request lands.
fn cmd_probes(platform: &Platform, rest: &str) {
    match rest {
        "" => {}
        "scan" => {
            let asked = super::now_ms();
            crate::hw::probes::SCAN_REQUESTED.store(true, std::sync::atomic::Ordering::Relaxed);
            say("probes: scan requested, waiting for the reading");
            let deadline = asked + PROBE_SCAN_WAIT.as_millis() as u64;
            loop {
                let fresh = platform.observed.read().is_ok_and(|o| {
                    o.probes.first().is_some_and(|p| p.ts_ms >= asked)
                });
                if fresh || super::now_ms() >= deadline {
                    if !fresh {
                        say("probes: no fresh reading yet (a firmware image coming in holds the bus, or none found); last snapshot:");
                    }
                    break;
                }
                thread::sleep(Duration::from_millis(200));
            }
        }
        other => {
            say(&format!("err: unknown `probes {other}`; try `probes` or `probes scan`"));
            return;
        }
    }

    let Ok(observed) = platform.observed.read() else {
        say("err: the snapshot is not readable");
        return;
    };
    if observed.probes.is_empty() {
        say("probes: none on the bus (or not read yet; try `probes scan`)");
        return;
    }
    let now = super::now_ms();
    for p in &observed.probes {
        let rom = granite_core::hal::rom_id_hex(p.rom);
        // A probe from the bus scan carries its ROM id as its name.
        let name = if p.name == rom { "-" } else { p.name.as_str() };
        let temp = match p.centi_c {
            Some(c) => format!("{:>7.2} C", f32::from(c) / 100.0),
            None => "   no answer".to_string(),
        };
        let age = now.saturating_sub(p.ts_ms) / 1000;
        let origin = match crate::hw::probes::origin_of(p.rom) {
            Some((o, _)) => o.as_str(),
            None => "unchecked",
        };
        say(&format!("{rom}  {name:<16} {temp}   {origin:<18} read {age} s ago"));
    }
    say(&format!(
        "-- {} probe(s); clone check: rom bytes 5-6 and scratchpad, `passes` is likely, not proven, genuine",
        observed.probes.len()
    ));
}

/// `crash`, `crash ack`, `crash clear` (ADR 0007 component 7), and with
/// the `crash-test` feature the two commands that break the board on
/// purpose.
fn cmd_crash(rest: &str) {
    let mut words = rest.split_whitespace();
    let what = words.next().unwrap_or("");
    let state = match what {
        "" | "show" => super::crash::state(),
        "ack" => super::crash::ack(false),
        "clear" => super::crash::ack(true),
        #[cfg(feature = "crash-test")]
        "test-panic" => super::crash::test_panic(),
        #[cfg(feature = "crash-test")]
        "test-wdt" => super::crash::test_watchdog(),
        other => {
            say(&format!(
                "err: unknown `crash {other}`; try `crash`, `crash ack` or `crash clear`"
            ));
            return;
        }
    };
    say(&format!("count     {}", state.count));
    say(&format!("unacked   {}", state.unacked));
    say(&format!("boot      {}", super::crash::boot_count()));
    match state.last {
        None => say("last      none; this controller has no crash on the record"),
        Some(last) => {
            say(&format!("reason    {}", last.reason));
            if let Some(panic) = last.panic.as_deref() {
                say(&format!("panic     {panic}"));
            }
            say(&format!("last      {}", last.summary()));
            match last.boot_unix {
                Some(unix) => say(&format!("when      unix {unix}")),
                None => say("when      unknown; sntp had not synced"),
            }
            if last.dump {
                say("dump      in flash: GET /api/v1/coredump");
            }
        }
    }
}

fn cmd_id(platform: &Platform) {
    let id = &platform.identity;
    say(&format!("device    {}", id.device_id));
    say(&format!(
        "mac       {}",
        super::identity::mac_string(&id.mac)
    ));
    say(&format!("fw        {}", super::FW_VERSION));
    say(&format!("image     {}", super::FW_COMMIT));
    say(&format!("built     {}", super::FW_BUILT));
    say(&format!("cert      sha256 {}", id.cert_sha256));
}

fn cmd_status(platform: &Platform) {
    let net = platform.net.status();
    say(&format!(
        "net       link {} {} {} gw {}",
        if net.link { "up" } else { "down" },
        net.mode.as_str(),
        if net.ip.is_empty() { "-" } else { &net.ip },
        if net.gateway.is_empty() {
            "-"
        } else {
            &net.gateway
        }
    ));
    if let Some(err) = net.error.as_ref() {
        say(&format!("net error {err}"));
    }
    match super::ota::info() {
        Ok(info) => say(&format!(
            "ota       running {} ({}), next {}, state {}",
            info.running,
            info.state,
            info.next,
            super::ota::ota_state()
        )),
        Err(e) => say(&format!("ota       unreadable: {e}")),
    }
    say(&format!("signing   {}", super::signing_summary()));
    // One line here, the detail under `link`.
    say(&format!(
        "plane     {} link",
        super::link_kind::summary()
    ));
    let uptime = super::now_ms() / 1000;
    say(&format!(
        "uptime    {} d {:02}:{:02}:{:02}",
        uptime / 86_400,
        (uptime % 86_400) / 3600,
        (uptime % 3600) / 60,
        uptime % 60
    ));
    let free = unsafe { esp_get_free_heap_size() };
    let low = unsafe { esp_get_minimum_free_heap_size() };
    say(&format!("heap      {free} free, {low} low water"));
    say(&format!("boot      {}", super::boot_reason()));
    say(&format!("time      {}", super::wall_clock_string()));
}

fn cmd_net(platform: &Platform) {
    let s = platform.net.status();
    say(&format!("link      {}", if s.link { "up" } else { "down" }));
    say(&format!("mode      {}", s.mode.as_str()));
    say(&format!("ip        {}", or_dash(&s.ip)));
    say(&format!("netmask   {}", or_dash(&s.netmask)));
    say(&format!("gateway   {}", or_dash(&s.gateway)));
    say(&format!("ipv6-ll   {}", or_dash(&s.ipv6_linklocal)));
    say(&format!("hostname  {}", or_dash(&s.hostname)));
    say(&format!("mdns      {}", if s.mdns { "on" } else { "off" }));
    say(&format!(
        "time      {}",
        if s.time_synced { "sntp" } else { "build stamp" }
    ));
    if s.deadman_fired {
        say("deadman   fired: dhcp was started as a fallback");
    }
    if s.confirm_pending {
        say(&format!(
            "confirm   pending, {} s left before a revert reboot",
            s.confirm_left_s
        ));
    }
}

fn or_dash(s: &str) -> &str {
    if s.is_empty() { "-" } else { s }
}

fn cmd_recovery_token(platform: &Platform) {
    say(&format!("recovery  {}", platform.identity.recovery_token));
    say("keep it with the MAC; POST /recover with it does a factory reset");
}

fn cmd_fleet_key(platform: &Platform) {
    match platform.identity.fleet_key_fingerprint() {
        Some(fp) => say(&format!("fleet-key sha256 {fp}")),
        None => say("fleet-key none configured"),
    }
}

fn cmd_set_password(platform: &Platform, rest: &str) {
    let pw = rest.trim();
    if pw.len() < 8 {
        say("err: the admin password must be at least 8 characters");
        return;
    }
    match platform.set_admin_password(pw) {
        Ok(()) => say("ok: admin password set"),
        Err(e) => say(&format!("err: {e}")),
    }
}

fn cmd_factory_reset(platform: &Platform, rest: &str) {
    if rest.trim() != "CONFIRM" {
        say("err: say `factory-reset CONFIRM`; this erases config and secrets");
        return;
    }
    say("ok: erasing everything but the factory namespace, then rebooting");
    thread::sleep(Duration::from_millis(300));
    match platform.store.lock() {
        Ok(mut store) => store.factory_reset(),
        Err(_) => {
            say("err: the store is locked; rebooting without erasing");
            super::planned_reboot("factory_reset_locked")
        }
    }
}
