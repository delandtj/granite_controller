//! Granite controller firmware (ADR 0001).
//!
//! Boot order, which is the part of this file that must not be rearranged:
//!
//!   1. link the patches the ESP-IDF build expects, and install the
//!      panic hook that keeps the message for the next boot (ADR 0007),
//!   2. install the log ring in front of the ESP-IDF logger, so the first
//!      lines of the boot are already in the ring and on the console,
//!   3. park GPIO10 and GPIO4 as inputs with pull-downs. They were the
//!      rev C expander resets (U14/U15 and the header expander); the
//!      controller-fd has no relays (ADR 0004 decision 1), and parking
//!      them keeps a rev C board under this image with its relays open
//!      and no pin floating. Keep it ahead of any other GPIO use.
//!   4. platform layer: NVS, config, identity, OTA probation, network,
//!   5. shared state: the `Observed` snapshot, the command channel, the
//!      event bus, and the dispatcher thread that joins them,
//!   6. the console on USB Serial/JTAG,
//!   7. the hardware layer and the three servers, at the points marked
//!      `// INTEGRATION:`: HTTPS and the JSON API, the MQTT worker, the
//!      Modbus supervisor, and the config watcher that connects a saved
//!      `sec.modbus` to the running listener,
//!   8. one free-heap line once everything is up, then the heartbeat,
//!      with one per-task stack census 120 s in.
//!
//! Pin map: docs/controller.md, section "MCU".

#[allow(unused_imports)]
use granite_fw as _;

use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::Duration;

use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::gpio::PinDriver;
use esp_idf_svc::hal::peripherals::Peripherals;
use granite_core::boot::BootPolicyWatch;
use granite_core::config::{Section, SwitchId};
use granite_core::confirm::Why;
use granite_core::dispatch::{DispatchCtx, SideEffect, SwitchRequest, SwitchVerb, dispatch};
use granite_core::hal::{
    BoardTemp, BusVoltage, DryInputs, LedPattern, PlaneLink, Probes, StatusLed,
};
use granite_core::jobs::JobLog;
use granite_core::modbus_map::{PLANE_FAULT_MASK, fault_bits, plane_faults};
use granite_core::msg::{Command, Event, EventKind, Reply, event_from_client, event_from_rule};
use granite_core::node::BootPolicy;
use granite_core::observed::{Observed, ProbeObs, Stamped};
use granite_core::plane::{ClientEvent, PlaneClient};
use granite_core::rules::RuleEngine;
use granite_core::{NodeId, Target};
use granite_fw::platform::{self, Platform};
use granite_fw::{http, hw, modbus, mqtt, switch};

/// Heartbeat interval of the idle loop.
const HEARTBEAT: Duration = Duration::from_secs(10);
/// Heartbeat tick at which the one stack census is logged: 120 s after
/// boot. Late enough that the servers have run their deep paths (a TLS
/// handshake, an OTA probation window, a Modbus connection), early enough
/// to still be in the log ring of a board somebody is watching. The
/// console's `stacks` command repeats it on demand.
const STACK_CENSUS_TICK: u64 = 120 / HEARTBEAT.as_secs();
/// Dispatcher tick: the plane client and the rule engine both need
/// regular ticks, and a command may arrive between two of them. 50 ms is
/// the poll cadence ADR 0004 decision 5 asks of the plane client.
const DISPATCH_TICK: Duration = Duration::from_millis(50);
/// Rule engine period (ADR component 5: every 1 s).
const RULES_PERIOD_MS: u64 = 1000;
/// Sense tick: the dry inputs, the TMP1075 and VIN are all 1 s in the
/// ADR.
const SENSE_TICK: Duration = Duration::from_secs(1);
/// How often the sense task walks the 1-wire bus again when the probe
/// list comes from the bus rather than the configuration, so a probe
/// plugged in later shows up without a reboot.
const PROBE_RESCAN_MS: u64 = 60_000;
/// The sense task's rescan flag (the console sets it too).
use hw::probes::SCAN_REQUESTED as PROBE_SCAN;
/// How often the config watcher looks for a `sec.modbus` change and
/// refreshes the broker state the status page reads.
const CONFIG_WATCH: Duration = Duration::from_secs(5);

/// The parts of the `nodes` section the sense thread works from.
///
/// They used to be read once at boot, which made `vin_trim`, the probe
/// names and `t_probe_s` reboot-only settings. [`apply_config`] now
/// pushes them here on every `nodes` save and the sense thread picks the
/// change up on its next tick (`generation` is what it compares).
#[derive(Debug, Clone, PartialEq, Eq)]
struct SenseCfg {
    /// Bumped on every real change.
    generation: u32,
    /// Configured probes as (ROM id, name). Empty means "use whatever the
    /// bus reported at boot", which is also the boot behaviour.
    probes: Vec<(u64, String)>,
    /// `t_probe_s` as milliseconds.
    probe_period_ms: u64,
    /// `nodes.vin_min_mv`.
    vin_min_mv: u32,
    /// `nodes.vin_max_mv`.
    vin_max_mv: u32,
}

/// Published by [`apply_config`], read by the sense thread.
static SENSE_CFG: Mutex<SenseCfg> = Mutex::new(SenseCfg {
    generation: 0,
    probes: Vec::new(),
    probe_period_ms: 10_000,
    vin_min_mv: 0,
    vin_max_mv: 0,
});

fn main() -> anyhow::Result<()> {
    // 1. Patches that the ESP-IDF build expects to find linked in.
    esp_idf_svc::sys::link_patches();
    // The panic hook, before anything that could panic (ADR 0007
    // component 1): it writes the message and the task into RTC no-init
    // memory for the next boot to find, and chains to std's default, so
    // the console still gets the line it always did.
    platform::crash::install_panic_hook();
    platform::ota::rtc_watchdog_at_boot();
    // Bench test of the hardware probation deadline: an image on
    // probation hangs before the probation thread exists.
    #[cfg(feature = "boot-hang-test")]
    if platform::ota::is_pending_verify() {
        esp_idf_svc::log::EspLogger::initialize_default();
        log::warn!("boot-hang-test: hanging on probation; the RTC watchdog has to reset the chip");
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
    }

    // 2. The log ring replaces EspLogger::initialize_default: it forwards
    //    to the ESP-IDF logger and keeps the last 16 KB for `log tail`.
    if !platform::logring::init() {
        esp_idf_svc::log::EspLogger::initialize_default();
        log::warn!("log ring could not be installed; falling back to the plain ESP-IDF logger");
    }

    // A password hash pauses one tick every KDF_CHUNK rounds, so the idle
    // task runs and a queue of logins cannot trip the task watchdog. A
    // whole tick (CONFIG_FREERTOS_HZ=100): ESP-IDF's usleep busy-waits
    // anything shorter, which would not yield at all.
    granite_core::api::set_kdf_pause(|| std::thread::sleep(std::time::Duration::from_millis(10)));

    let peripherals = Peripherals::take()?;
    let pins = peripherals.pins;

    // 3. There is no expander to hold in reset any more (ADR 0004
    //    decision 1): the photoMOS relays, U14 and U15 are gone with the
    //    rev C node section, and nothing this firmware drives can move a
    //    node by itself. The two reset lines of the rev C board are
    //    parked as inputs so a rev C board under a rev D image leaves
    //    its relays open (both lines have pull-downs) and neither pin is
    //    left floating.
    let _parked_exp_reset_int =
        PinDriver::input(pins.gpio10, esp_idf_svc::hal::gpio::Pull::Down)?;
    let _parked_header_reset = PinDriver::input(pins.gpio4, esp_idf_svc::hal::gpio::Pull::Down)?;

    // 4 and 5. Shared state first, because the platform layer wants the
    //          command sender and the snapshot handle.
    let observed = Arc::new(RwLock::new(Observed::new()));
    let (commands, commands_rx) = granite_fw::http::CommandChannel::new();
    // Modbus input register 13 (granite_core::modbus_map::fault_bits).
    // Whoever notices a fault sets its bit; the Modbus server only reads.
    let faults = Arc::new(AtomicU16::new(0));
    // Fault bit 10 follows the crash record, which the platform layer
    // writes on a task of its own, so it gets the word rather than
    // being polled for it (ADR 0007 component 6).
    platform::crash::set_fault_word(Arc::clone(&faults));

    // Kept alive: the ESP-IDF event loop outlives a failed Ethernet
    // bring-up and the network thread subscribes to it.
    let sysloop = EspSystemEventLoop::take()?;
    // The network hardware. With `--features wifi-dev` the network thread
    // brings up the radio instead of the W5500 (platform::wifi_dev): a
    // devboard has no W5500, and without a network nothing above the
    // hardware layer can be exercised. The default image has no radio
    // code in it at all.
    // SPI2 on GPIO19 / 20 / 21 carries the W5500 and, in an FD build,
    // the MCP2518FD (ADR 0006 decision 9). The bus driver is built here,
    // before either device: the network thread takes a reference and so
    // does the hardware layer.
    let spi = platform::net::spi_bus(peripherals.spi2, pins.gpio19, pins.gpio20, pins.gpio21)?;
    let net_hw = platform::net::NetHw {
        spi,
        pins: platform::net::EthPins {
            cs: pins.gpio18,
            int: pins.gpio22,
            rst: pins.gpio23,
        },
        #[cfg(feature = "wifi-dev")]
        modem: peripherals.modem,
    };

    let platform = platform::init(
        net_hw,
        sysloop.clone(),
        Arc::clone(&commands),
        Arc::clone(&observed),
    )?;

    log::info!(
        "granite-fw {} ({}, built {}) on {}, boot reason {}",
        platform::FW_VERSION,
        platform::FW_COMMIT,
        platform::FW_BUILT,
        platform.device_id(),
        platform::boot_reason()
    );
    log::info!("image signing: {}", platform::signing_summary());
    // Which plane link this image drives, and that the marker an OTA
    // upload looks for survived the build (ADR 0006 component 7).
    log::info!("plane link: {}", platform::link_kind::summary());

    // INTEGRATION: hw::init. It brings up the two I2C buses, the status
    // LED, the probes, the TMP1075, the VIN ADC, the plane link (a stub
    // until the rev D board exists) and the dry inputs.
    //
    // A hardware layer that does not come up is logged, not fatal: the
    // USB console and the network have to stay reachable on a board
    // whose I2C bus is dead. The dispatcher then runs with no plane
    // link at all, which refuses every node command honestly - exactly
    // what a controller with no plane does (ADR 0004 decision 6).
    let vin_trim = platform.config().nodes.vin_trim;
    let hw = hw::init(hw::HwInit {
        // GPIO0 / GPIO2 / GPIO3 belong to whichever link this image was
        // built for (hw::mod, "The two links, and the pins they take").
        #[cfg(feature = "link-i2c")]
        plane_int: pins.gpio0,
        #[cfg(feature = "link-i2c")]
        int_sda: pins.gpio2,
        #[cfg(feature = "link-i2c")]
        int_scl: pins.gpio3,
        #[cfg(feature = "link-canfd")]
        spi,
        #[cfg(feature = "link-canfd")]
        can_stb: pins.gpio0,
        #[cfg(feature = "link-canfd")]
        can_cs: pins.gpio2,
        #[cfg(feature = "link-canfd")]
        can_int: pins.gpio3,
        status_led: pins.gpio1,
        ext_sda: pins.gpio6,
        ext_scl: pins.gpio7,
        vin: pins.gpio5,
        onewire: pins.gpio16,
        uart_rx: pins.gpio17,
        adc1: peripherals.adc1,
        vin_trim,
    });

    // 6. The console. Physical access is full access; it is the way in
    //    when the network is not.
    platform::console::start(Arc::clone(&platform));
    if let Ok(hw) = &hw {
        platform::console::set_ext_bus(hw.ext_i2c.bus().clone());
    }

    // Modbus fault bit 5: a config section that could not be read fell
    // back to its defaults at boot. platform::init logged and published
    // that, but it does not keep the list, so this is a second read of
    // the same sections (a few milliseconds of NVS, once). The bit stays
    // set until the section is written again, which the dispatcher sees.
    let fallback_sections: Vec<Section> = match platform.store.lock() {
        Ok(mut store) => store
            .load_config()
            .1
            .into_iter()
            .map(|fb| fb.section)
            .collect(),
        Err(_) => Vec::new(),
    };
    if !fallback_sections.is_empty() {
        faults.fetch_or(fault_bits::CONFIG_FALLBACK, Ordering::Relaxed);
    }

    // 5b. The dispatcher: the single consumer of the command channel. It
    //     owns the relay driver, because the actuator state machine is
    //     single-threaded and this is the only thread that ticks it.
    let dispatcher_platform = Arc::clone(&platform);
    match hw {
        Ok(hw) => {
            let plane = hw.plane;
            let dry = hw.dry;
            let led = hw.led;
            let probes = hw.probes;
            let board_temp = hw.board_temp;
            let vin = hw.vin;

            start_sense(
                Arc::clone(&platform),
                dry,
                probes,
                board_temp,
                vin,
                Arc::clone(&faults),
            );
            // The devboard RGB mirror (`rgb-led`) shares the one pattern
            // handle, so it can never disagree with the GPIO1 LED.
            #[cfg(feature = "rgb-led")]
            let rgb = led.clone();
            start_led(Arc::clone(&platform), led, Arc::clone(&faults));
            #[cfg(feature = "rgb-led")]
            if let Err(e) = hw::rgb::start(rgb, mqtt::connected) {
                log::error!("rgb mirror did not start: {e:#}");
            }

            let dispatch_faults = Arc::clone(&faults);
            match plane {
                Some(plane) => {
                    platform::spawn(c"dispatch", DISPATCH_STACK, move || {
                        dispatcher(
                            dispatcher_platform,
                            commands_rx,
                            plane,
                            dispatch_faults,
                            fallback_sections,
                        )
                    })?;
                }
                // The link hardware is not there (hw::init logged why).
                // Everything else runs; the planes are simply absent,
                // and the image will not confirm itself.
                None => {
                    faults.fetch_or(fault_bits::NO_PLANE, Ordering::Relaxed);
                    platform::spawn(c"dispatch", DISPATCH_STACK, move || {
                        dispatcher(
                            dispatcher_platform,
                            commands_rx,
                            platform::NoPlaneLink,
                            dispatch_faults,
                            fallback_sections,
                        )
                    })?;
                }
            }
        }
        Err(e) => {
            log::error!(
                "hardware layer did not come up ({e:#}); there is no plane link, so every node \
                 command will be refused as absent"
            );
            faults.fetch_or(fault_bits::NO_PLANE, Ordering::Relaxed);
            let dispatch_faults = Arc::clone(&faults);
            platform::spawn(c"dispatch", DISPATCH_STACK, move || {
                dispatcher(
                    dispatcher_platform,
                    commands_rx,
                    platform::NoPlaneLink,
                    dispatch_faults,
                    fallback_sections,
                )
            })?;
        }
    }

    // The HTTPS setup page and /api/v1, on the device certificate the
    // platform layer generated or loaded. The http module keeps the
    // handle: dropping it stops the servers, which is what a firmware
    // pull does for as long as it downloads.
    let http_ctx = platform::api_impl::http_ctx(&platform);
    match http::start(http_ctx.clone()) {
        Ok(handle) => {
            log::info!(
                "https on {} with cert sha256 {}",
                platform::api_impl::HTTPS_PORT,
                platform.identity.cert_sha256
            );
            http::keep(handle, http_ctx);
        }
        Err(e) => {
            // A board that cannot serve the page is still reachable over
            // the console and MQTT, and must not reboot-loop.
            log::error!("http server did not start: {e:#}");
        }
    }

    // INTEGRATION: the MQTT client (ADR component 7). The worker thread is
    // started whatever the configuration says: it idles on the config when
    // there is no broker to talk to and connects as soon as the section
    // says it may, so enabling MQTT or changing the broker needs no reboot
    // (ADR component 6, commit-confirm). The handle is kept: dropping it
    // stops the worker.
    //
    // The probation ladder waits for a broker only when one is
    // configured: an image on probation with MQTT off confirms on an
    // authenticated HTTPS request instead. platform::init already armed
    // that flag (it reads the config first, and the ladder has to be
    // watching before the link comes up); the call is idempotent, and
    // repeating it here keeps it next to the worker it is about.
    let cfg_at_boot = platform.config();
    if cfg_at_boot.mqtt.enabled {
        platform::ota::expect_broker();
    }
    let _mqtt = match mqtt::start(mqtt::MqttCtx {
        config: Box::new({
            let p = Arc::clone(&platform);
            move || p.config()
        }),
        secrets: Box::new({
            let p = Arc::clone(&platform);
            move || {
                p.store
                    .lock()
                    .map(|mut s| s.load_secrets())
                    .unwrap_or_default()
            }
        }),
        observed: Arc::clone(&platform.observed),
        events: platform.events.subscribe_replay(),
        // The worker applies `sys.log_level` itself, so it subscribes to
        // everything the ring sees and filters live.
        logs: platform::logring::subscribe(log::Level::Trace),
        commands: Box::new({
            let channel = Arc::clone(&platform.commands);
            move |cmd, reply| channel.send(cmd, reply)
        }),
        host: Box::new({
            let p = Arc::clone(&platform);
            move || mqtt::HostStatus {
                ip: p.net.status().ip,
                uptime_s: (platform::now_ms() / 1000) as u32,
                boot_reason: platform::boot_reason(),
                ota_state: platform::ota::ota_state().to_string(),
                boot: p.boot_id.clone(),
            }
        }),
        device_id: platform.device_id().to_string(),
        fw_version: platform::FW_VERSION.to_string(),
        // Probation step 3a.
        on_connect: Some(Box::new(platform::ota::mark_broker)),
        // mqtt.auto_confirm_on_connect: a session on the staged section is
        // the confirm (ADR component 6). Does nothing when the section is
        // not staged.
        staged_generation: Box::new({
            let p = Arc::clone(&platform);
            move |cfg| platform::api_impl::mqtt_generation(&p, cfg)
        }),
        confirm_staged: Box::new({
            let p = Arc::clone(&platform);
            move |generation| platform::api_impl::auto_confirm_mqtt(&p, generation)
        }),
    }) {
        Ok(handle) => {
            if handle.enabled_at_start() {
                log::info!(
                    "mqtt worker started for {}:{}",
                    cfg_at_boot.mqtt.host,
                    cfg_at_boot.mqtt.port
                );
            }
            Some(handle)
        }
        Err(e) => {
            // A broker that cannot be used must not stop the board from
            // serving its page: the configuration is the thing to fix.
            log::error!("mqtt worker did not start: {e:#}");
            None
        }
    };

    // INTEGRATION: the block-switch worker (ADR 0006 components 17, 18
    // and 26). Started whatever the configuration says, like the MQTT
    // worker: it idles on the `switch` and `switch2` sections and starts
    // polling as soon as one says it may, which is what makes a staged
    // switch change testable before it is confirmed. It is also the only
    // thread that may talk to a switch, and it serves the two in turn.
    let _switch = match switch::start(switch::SwitchCtx {
        config: Box::new({
            let p = Arc::clone(&platform);
            move || p.config()
        }),
        password: Box::new({
            let p = Arc::clone(&platform);
            move |which| {
                p.store
                    .lock()
                    .map(|mut s| s.load_secrets().switch_password_of(which).to_string())
                    .unwrap_or_else(|_| {
                        String::from(granite_core::config::SWITCH_DEFAULT_PASSWORD)
                    })
            }
        }),
        unsettled: Box::new(|which| platform::api_impl::is_unsettled(which.section())),
        observed: Arc::clone(&platform.observed),
        events: Box::new({
            let p = Arc::clone(&platform);
            move |event| p.publish(event)
        }),
        faults: Arc::clone(&faults),
        own_mac: platform::identity::mac_string(&platform.identity.mac),
    }) {
        Ok(handle) => {
            for which in granite_core::config::SwitchId::ALL {
                let cfg = cfg_at_boot.switch_cfg(which);
                if cfg.should_poll() {
                    log::info!(
                        "switch worker started for {} at {} ({})",
                        which.key(),
                        cfg.host,
                        if cfg.manage { "managed" } else { "read-only" }
                    );
                }
            }
            Some(handle)
        }
        Err(e) => {
            // A switch that cannot be polled must not stop the board.
            log::error!("switch worker did not start: {e:#}");
            None
        }
    };

    // INTEGRATION: the Modbus TCP server (ADR component 9). Started
    // unconditionally: what `start` spawns is the supervisor, and it binds
    // the listener only while `sec.modbus` says it may (enabled plus a
    // usable allow-list). It logs the reason either way.
    let modbus = match modbus::start(modbus::ModbusCtx {
        observed: Arc::clone(&platform.observed),
        commands: Arc::clone(&platform.commands),
        config: cfg_at_boot.sec.modbus.clone(),
        fw: modbus::fw_version(),
        faults: Arc::clone(&faults),
        events: platform.events.subscribe(),
    }) {
        Ok(handle) => Some(handle),
        Err(e) => {
            log::error!("modbus supervisor did not start: {e:#}");
            None
        }
    };

    // The config watcher: the one thing that turns a saved `sec` section
    // into a running (or stopped) Modbus listener, and the one thing that
    // keeps the status page's MQTT box current.
    start_config_watch(Arc::clone(&platform), modbus.clone(), Arc::clone(&faults));

    // Everything is up, so this is the heap number that matters: it is
    // measured once, after the servers have allocated their buffers and
    // before any traffic (ADR 0001 component 27).
    log::info!("boot complete: heap {}", platform::mem::summary());

    let mut ticks: u64 = 0;
    // The low-heap watch (ADR 0001 component 27): sampled on the
    // heartbeat the firmware already has, and one `sys` event per
    // crossing. Report only.
    let mut heap_watch = granite_core::heap::HeapWatch::new();
    // The low-water mark at the last look. When it moved, the heap was
    // that low at some point since, however it reads right now: a dip
    // of a second between two looks counts (soak of 2026-11-17: 29 KB
    // during a pull and no event).
    let mut low_seen = u32::MAX;
    loop {
        // The live RTC frame (ADR 0007 component 2): the uptime and the
        // running version, so the boot after a crash knows both even
        // when no dump was written. Written first in the tick, before
        // anything that could block: a brown-out takes the board at any
        // moment and whatever is in the frame then is what survives.
        platform::crash::heartbeat();
        if ticks == STACK_CENSUS_TICK {
            for line in platform::tasks::lines() {
                log::info!("stacks: {line}");
            }
        }
        let net = platform.net.status();
        let (free, low, largest) = platform::mem::figures();
        log::info!(
            "heartbeat {ticks} ({} s uptime), {}, link {}, ip {}, ota {}, heap {free}/{low} \
             bytes, largest block {largest}",
            ticks * HEARTBEAT.as_secs(),
            platform.device_id(),
            if net.link { "up" } else { "down" },
            if net.ip.is_empty() { "-" } else { &net.ip },
            platform::ota::ota_state()
        );
        let least = if low < low_seen { low } else { free };
        low_seen = low_seen.min(low);
        if let Some(edge) = heap_watch.sample(least, largest) {
            match edge {
                granite_core::heap::HeapEdge::Low { .. } => {
                    log::error!("heap is low: {}", edge.detail())
                }
                granite_core::heap::HeapEdge::Ok { .. } => {
                    log::warn!("heap is back: {}", edge.detail())
                }
            }
            platform.publish(granite_core::msg::sys_event(
                platform::now_ms(),
                edge.what(),
                Some(edge.detail()),
            ));
        }
        ticks += 1;
        thread::sleep(HEARTBEAT);
    }
}

/// The one dispatcher (ADR 0001, "Tasks and data flow"; ADR 0004
/// decisions 5 and 6).
///
/// Owns the plane client, the job log and the rule engine, because all
/// three are single-threaded state machines that only this thread ticks,
/// and the client is the only thing that may touch the plane link.
/// Commands arrive from MQTT, HTTP and Modbus through one channel, go
/// through `granite_core::dispatch`, come back as an `accepted` reply
/// with a job id, and are answered again later - when the plane reports
/// the job - with an ack event the waiting transports resolve against.
/// ### Why this thread keeps its own `Config`
///
/// An HTTP request holds the write guard on `platform.config` for its
/// whole lifetime (`granite_core::api::ApiCtx` takes `&mut Config`) and
/// may, inside that, send a command down this channel and wait for the
/// ack. If this thread then blocked on the same lock, the request and the
/// dispatcher would wait for each other. So: a local working copy,
/// `try_write` to publish a change this thread made, `try_read` to pick
/// up a change the HTTP task made, and never a blocking wait.
/// Stack of the dispatcher thread.
///
/// The PlaneClient used to be 8.5 KB of this frame (MAX_PLANES plane
/// states and an answer buffer), and with `lto = true` its constructor is
/// inlined here, so the value briefly existed twice: that overflowed a
/// 12 KB stack on a rev C board, and a measurement on 2026-11-04 (console
/// `stacks`) still showed 20.4 KB of 24 KB used, 83 %. Those two members
/// are boxed now (`granite_core::plane::PlaneClient`), so the client is
/// under 512 bytes of frame and nothing here scales with MAX_PLANES.
/// The 24 KB stays: what is left is the dispatcher's own working set -
/// the rule engine, the job log and a `Config` working copy - plus
/// whatever mbedTLS and the JSON paths reached from here need, and none of
/// that has been measured on its own.
const DISPATCH_STACK: usize = 24 * 1024;

fn dispatcher<L: PlaneLink>(
    platform: Arc<Platform>,
    commands: Receiver<granite_fw::http::CommandRequest>,
    mut link: L,
    faults: Arc<AtomicU16>,
    fallback_sections: Vec<Section>,
) {
    // `link` is the hardware layer's plane link when it came up, and
    // platform::NoPlaneLink (which NAKs every address) when it did not.
    let mut plane = PlaneClient::new(platform::random_u32());
    let mut jobs = JobLog::new();
    let mut rules = RuleEngine::new();
    // The rules and the plane client live here: a hang must not go
    // unnoticed. Every wait in this loop is bounded (DISPATCH_TICK,
    // try-locks).
    platform::watch_this_thread("dispatcher");

    let mut cfg = platform.config();
    apply_config(&platform, &cfg, &mut plane, &mut rules);
    // The nodes the controller last commanded off, kept across reboots
    // (ADR 0004, "What an Expert Would Ask"): a plane that lost its own
    // state is put back from this.
    if let Ok(mut store) = platform.store.lock() {
        let saved = store.load_intended_off();
        if !saved.is_empty() {
            log::info!("intended-off set from NVS: {saved:?}");
        }
        plane.load_intended_off(&saved);
    }

    let mut last_rules_ms = 0u64;
    // Set when this thread changed `cfg` and the shared copy has not
    // caught up yet.
    let mut push_pending = false;
    // Switch sections staged here that their worker has not been told of:
    // it applies what the shared copy says, so that has to be there first.
    let mut staged_switches: Vec<SwitchId> = Vec::new();
    // Boot policy (ADR 0004 decision 2): once per *plane* boot, never
    // because this controller started (granite_core::boot).
    let mut boot_policies = BootPolicyWatch::new();
    // The node states the last snapshot carried, so a change can be
    // published (ADR 0004 decision 7).
    let mut last_states: Vec<(NodeId, String, String)> = Vec::new();
    // Sections that fell back to their defaults at boot (fault bit 5).
    let mut fallback_pending = fallback_sections;

    loop {
        platform::feed_task_watchdog();
        let now = platform::now_ms();
        let mut events = Vec::new();

        match commands.recv_timeout(DISPATCH_TICK) {
            Ok((cmd, reply)) => {
                let snapshot = platform
                    .observed
                    .read()
                    .map(|o| o.clone())
                    .unwrap_or_else(|_| Observed::new());
                let before = cfg.clone();
                let device_id = platform.identity.device_id.clone();
                // What is waiting for a confirmation, so `config_confirm`
                // and `config_revert` can answer "nothing is staged"
                // (ADR 0001 component 6).
                let staged = platform::api_impl::staged_sections();
                let mut ctx = DispatchCtx {
                    now_ms: now,
                    device_id: &device_id,
                    observed: &snapshot,
                    plane: &mut plane,
                    jobs: &mut jobs,
                    rules: &mut rules,
                    config: &mut cfg,
                    staged: &staged,
                    verify_sig: None,
                };
                let mut out = dispatch(&cmd, &mut ctx);

                // `plane_log` is answered from a read taken for the
                // command and not from the client's cache (ADR 0004,
                // "As built"). The dispatcher has no link; this task
                // owns it, so the read happens here, before the ack
                // goes out. It is one LOG block over a link this loop
                // reads from every cycle anyway.
                let mut log_read: Option<(u8, u8)> = None;
                out.effects.retain(|effect| {
                    if let SideEffect::ReadPlaneLog { address, plane } = effect {
                        log_read = Some((*address, *plane));
                        false
                    } else {
                        true
                    }
                });
                if let Some((address, number)) = log_read {
                    let fresh = plane.read_plane_log_now(address, now, &mut link);
                    match granite_core::dispatch::plane_log_data(
                        number,
                        plane.plane_log(address),
                        !fresh,
                    ) {
                        Ok(data) => out.reply = out.reply.with_data(data),
                        Err(e) => log::warn!("plane log payload could not be built: {e}"),
                    }
                }

                // What the ack claims is in the flash has to be there.
                store_before_ack(&platform, &mut cfg, &before, &cmd, &mut out);

                let _ = reply.send(out.reply.clone());
                if let Some(job) = out.job() {
                    events.push(Event::new(
                        now,
                        EventKind::Accepted {
                            id: cmd.id.clone(),
                            action: cmd.action,
                            target: cmd.target,
                            job,
                            outcome: granite_core::msg::Outcome::Accepted,
                        },
                    ));
                }
                for effect in out.effects {
                    // A section that fell back at boot is trustworthy
                    // again the moment it is written (fault bit 5).
                    if let SideEffect::SaveSection(section) = &effect {
                        fallback_pending.retain(|s| s != section);
                        if fallback_pending.is_empty() {
                            faults.fetch_and(!fault_bits::CONFIG_FALLBACK, Ordering::Relaxed);
                        }
                    }
                    if let SideEffect::StageSection(section) = &effect
                        && let Some(which) = SwitchId::of_section(*section)
                        && !staged_switches.contains(&which)
                    {
                        staged_switches.push(which);
                    }
                    apply_effect(&platform, &cfg, &cmd, effect);
                }
                if cfg != before {
                    push_pending = true;
                    apply_config(&platform, &cfg, &mut plane, &mut rules);
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                log::error!("dispatcher: every command sender is gone; stopping");
                return;
            }
        }

        // Publish a local config change, or pick up someone else's. Never
        // blocking: see the note on this function.
        if push_pending {
            if let Ok(mut shared) = platform.config.try_write() {
                *shared = cfg.clone();
                push_pending = false;
            }
        } else if let Ok(shared) = platform.config.try_read()
            && *shared != cfg
        {
            let next = shared.clone();
            drop(shared);
            // The HTTP API writes a section itself (api::put_section), so
            // this is where a fallback section stops being a fallback on
            // that path (fault bit 5).
            if !fallback_pending.is_empty() {
                fallback_pending.retain(|s| cfg.section_json(*s).ok() == next.section_json(*s).ok());
                if fallback_pending.is_empty() {
                    faults.fetch_and(!fault_bits::CONFIG_FALLBACK, Ordering::Relaxed);
                }
            }
            cfg = next;
            apply_config(&platform, &cfg, &mut plane, &mut rules);
        }

        if !push_pending {
            for which in staged_switches.drain(..) {
                // Given up or refused in the meantime.
                if platform::api_impl::is_staged(which.section()) {
                    submit_staged(which);
                }
            }
        }

        // The plane client: discovery, the poll schedule, EXP_INT, the
        // commands in flight, the config push and an update (ADR 0004
        // decision 5). One bounded call; it never blocks.
        plane.poll(now, &mut link);

        // What the planes said.
        for event in plane.drain_events() {
            // A line out of a plane's own log ring is a log line, not an
            // event: it goes into the controller's ring under the target
            // `planeN`, which is what puts it on `.../log` (ADR 0004,
            // "Plane log readout").
            if let ClientEvent::PlaneLog {
                address,
                level,
                text,
                uptime_ms,
            } = &event
            {
                log_plane_line(*address, *level, text, *uptime_ms);
                continue;
            }
            if let Some(published) = event_from_client(&event, now) {
                events.push(published);
            }
        }
        // The jobs they finished: the ack of ADR 0004 decision 6, on the
        // command's own id, plus the event the waiting transports watch
        // for. A command that fanned out over `all` reports once, when
        // the last of its jobs is in.
        for finished in plane.drain_jobs() {
            let done = jobs.finish(&finished, now);
            if !finished.outcome.is_ok() {
                log::warn!(
                    "job {} ({}) ended as {}",
                    finished.id,
                    finished.command.verb(),
                    finished.outcome
                );
            }
            // A node whose power the controller moved is the only
            // evidence the block switch's link edges can be read
            // against, so every such job is handed to the switch
            // worker (ADR 0006 component 22). Whoever asked for it: a
            // command, a rule or the boot policy.
            if let Some(action) = granite_core::switch::bind::action_of(&finished) {
                switch::note_node_action(action);
            }
            if let Some(event) = done.event {
                events.push(Event::new(now, event));
            }
        }
        // The intended-OFF set is persisted, so it survives a reboot of
        // the controller as well as of a plane.
        if plane.take_intent_dirty()
            && let Ok(mut store) = platform.store.lock()
            && let Err(e) = store.save_intended_off(plane.intended_off())
        {
            log::warn!("intended-off set could not be stored: {e}");
        }

        // Refresh the parts of the snapshot this thread owns. The sense
        // task owns the rest.
        if let Ok(mut observed) = platform.observed.write() {
            observed.refresh_planes(&plane);
            jobs.apply(&mut observed);
            observed.uptime_s = Stamped::new((now / 1000) as u32, now);
            let net = platform.net.status();
            observed.link_up = Stamped::new(net.link, now);
            if net.link && !net.ip.is_empty() {
                platform::ota::mark_link();
            }
        }

        // Modbus fault bits 0, 1 and 7: what the planes are doing. The
        // decision is granite_core's (host-tested), this only applies
        // it: bit 0 plane lost, bit 1 node fault, bit 7 no plane.
        {
            let snapshot = platform
                .observed
                .read()
                .map(|o| o.clone())
                .unwrap_or_else(|_| Observed::new());
            let set = plane_faults(&snapshot);
            faults.fetch_or(set, Ordering::Relaxed);
            faults.fetch_and(!(PLANE_FAULT_MASK & !set), Ordering::Relaxed);

            // A node whose state changed on either axis.
            let now_states: Vec<(NodeId, String, String)> = snapshot
                .nodes
                .iter()
                .map(|n| {
                    (
                        n.node,
                        String::from(n.power.as_str()),
                        String::from(n.host.as_str()),
                    )
                })
                .collect();
            for (node, power, host) in &now_states {
                let before = last_states.iter().find(|(id, ..)| id == node);
                let changed = match before {
                    None => true,
                    Some((_, p, h)) => p != power || h != host,
                };
                if changed {
                    events.push(Event::new(
                        now,
                        EventKind::NodeState {
                            node: *node,
                            power: power.clone(),
                            host: host.clone(),
                        },
                    ));
                }
            }
            last_states = now_states;

            // The boot policies (ADR 0004 decision 2), from the same
            // snapshot. granite_core::boot decides when they run: on a
            // plane boot - its boot count moved, or it came up saying
            // it lost its intended state - and never because this
            // controller restarted ("the controller reboots: does any
            // node change state? No"). A node whose plane is not there
            // is refused like any other absent node, which the log
            // says.
            //
            // A node in the intended-OFF set is left alone whatever its
            // policy says, and the skip is logged: the operator's last
            // rail-off command outlives a power loss (ADR 0004, "Boot
            // policy and the intended-OFF set"). The set is read here,
            // when the policies run, so a restore from NVS or a slot
            // report that was still on its way cannot be missed.
            let run = boot_policies.due(now, &snapshot, &cfg.nodes, plane.intended_off());
            // Warn, not info: a node that stays dark against its boot
            // policy is something an operator (or the anomaly detection
            // reading the `log` topic at the default `warn`) should see.
            for (node, policy) in &run.skipped {
                log::warn!("boot policy {policy} skipped, node {node} intended off");
            }
            for (node, policy) in run.apply {
                let action = match policy {
                    BootPolicy::Leave => continue,
                    BootPolicy::On => granite_core::msg::CommandKind::On,
                    BootPolicy::Off => granite_core::msg::CommandKind::Off,
                };
                let cmd = Command::new(format!("boot-{node}"), action)
                    .with_target(Target::Node(node));
                let device_id = platform.identity.device_id.clone();
                let mut ctx = DispatchCtx {
                    now_ms: now,
                    device_id: &device_id,
                    observed: &snapshot,
                    plane: &mut plane,
                    jobs: &mut jobs,
                    rules: &mut rules,
                    config: &mut cfg,
                    // A boot policy is a node verb; it never confirms
                    // configuration.
                    staged: &[],
                    verify_sig: None,
                };
                let out = dispatch(&cmd, &mut ctx);
                match out.job() {
                    Some(job) => log::info!("boot policy {policy} on node {node}: job {job}"),
                    None => log::warn!(
                        "boot policy {policy} on node {node} refused: {}",
                        out.reply.error.unwrap_or_default()
                    ),
                }
            }
        }

        // Rules once a second, against the snapshot, broker or no broker.
        if now.saturating_sub(last_rules_ms) >= RULES_PERIOD_MS {
            last_rules_ms = now;
            let snapshot = platform
                .observed
                .read()
                .map(|o| o.clone())
                .unwrap_or_else(|_| Observed::new());
            for fired in rules.tick(now, &snapshot) {
                // A retry is the same firing: it was reported already.
                if !fired.retry {
                    log::warn!(
                        "rule {} ({}) fired on {} with value {}",
                        fired.rule_id,
                        fired.name,
                        fired.target,
                        fired
                            .value
                            .map_or_else(|| String::from("missing"), |v| v.to_string())
                    );
                    platform.publish(event_from_rule(&fired, now));
                }
                // A force_off from a rule carries `force` (Fired::command).
                if let Some(cmd) = fired.command() {
                    let device_id = platform.identity.device_id.clone();
                    let mut ctx = DispatchCtx {
                        now_ms: now,
                        device_id: &device_id,
                        observed: &snapshot,
                        plane: &mut plane,
                        jobs: &mut jobs,
                        rules: &mut rules,
                        config: &mut cfg,
                        // A rule acts on nodes; it never confirms
                        // configuration.
                        staged: &[],
                        verify_sig: None,
                    };
                    let out = dispatch(&cmd, &mut ctx);
                    rules.acted(fired.rule_id, out.reply.ok, now);
                    if out.reply.ok && fired.retry {
                        log::warn!("rule {}: {} accepted after all", fired.rule_id, cmd.action);
                    }
                    if !out.reply.ok && !fired.retry {
                        log::warn!(
                            "rule {} could not act: {}{}",
                            fired.rule_id,
                            out.reply.error.clone().unwrap_or_default(),
                            if fired.action.takes_power() {
                                "; trying again every 5 s while its condition holds"
                            } else {
                                ""
                            }
                        );
                        events.push(Event::new(
                            now,
                            EventKind::ActionFailed {
                                id: cmd.id.clone(),
                                node: cmd.target.node(),
                                action: cmd.action,
                                error: out.reply.error.unwrap_or_default(),
                                // The submit's own typed end: the text
                                // is the refusal's sentence, so the
                                // event says `refused` with its code
                                // (ADR 0009 components 2 and 7).
                                outcome: out.reply.outcome,
                                code: out.reply.code,
                                latch: out.reply.latch,
                                // A rule that could not even dispatch
                                // cut nothing.
                                hard_cut: false,
                                rail_cut: false,
                            },
                        ));
                    }
                }
            }
        }

        for event in events {
            platform.publish(event);
        }
    }
}

/// Put one line of a plane's own log ring into the controller's log ring
/// (ADR 0004, "Plane log readout").
///
/// The target is `planeN`, the name the plane has everywhere else, and
/// the level is the plane's own mapped onto the controller's, so
/// `sys.log_level` filters these lines exactly as it filters the
/// controller's. The log ring is what publishes them on `.../log`, so
/// nothing here knows about MQTT.
fn log_plane_line(address: u8, level: u8, text: &str, uptime_ms: u32) {
    use granite_core::plane::log as plane_log;

    let target = plane_log::log_target(address);
    let message = plane_log::log_message(text, uptime_ms);
    log::log!(
        target: target.as_str(),
        platform::logring::level_of(plane_log::log_level(level)),
        "{message}"
    );
}

/// Push the rule set, the plane update policy and the host-detect
/// threshold from `cfg` into the state machines this thread owns.
///
/// The per-node settings are read when a command is dispatched, so
/// nothing has to be pushed for them (ADR 0004 decisions 2 and 4).
/// `nodes.host_detect_w` and `nodes[].front_panel` are the exceptions:
/// the host axis is derived on the poll path, so the threshold and the
/// nodes with no front panel have to live in the plane client.
///
/// Also pushes what the other thread caches: the VIN trim into the ADC
/// reader and the probe list, probe period and VIN window into
/// [`SENSE_CFG`]. Those four used to be read once at boot, so editing
/// them needed a reboot; they now apply on the next sense tick.
fn apply_config(
    platform: &Arc<Platform>,
    cfg: &granite_core::config::Config,
    plane: &mut PlaneClient,
    rules: &mut RuleEngine,
) {
    let _ = platform;
    rules.set_rules(cfg.rules.rules.clone());
    plane.set_policy(cfg.nodes.plane_update);
    plane.set_host_detect_dw(cfg.nodes.host_detect_dw());
    plane.set_host_running_dw(cfg.nodes.host_running_dw());
    plane.set_no_front_panel(cfg.nodes.no_front_panel_mask());
    hw::vin::set_trim(cfg.nodes.vin_trim);
    push_sense_cfg(cfg);
    // `sys.log_level` used to be read once at boot, so a saved level only
    // took effect after a reboot. It is one atomic store: set it on every
    // change, staged or reverted values included.
    platform::logring::set_publish_level(cfg.sys.log_level);
}

/// Publish the sense thread's share of the `nodes` section. The
/// generation only moves when something really changed, so the sense
/// thread does not rebuild its probe list on every save.
fn push_sense_cfg(cfg: &granite_core::config::Config) {
    let probes: Vec<(u64, String)> = cfg
        .nodes
        .probes
        .iter()
        .filter_map(|p| granite_core::hal::rom_id_from_hex(&p.rom).map(|rom| (rom, p.name.clone())))
        .collect();
    let Ok(mut live) = SENSE_CFG.lock() else {
        log::error!("sense config: the handoff lock is poisoned; keeping the old values");
        return;
    };
    let next = SenseCfg {
        generation: live.generation.wrapping_add(1),
        probes,
        probe_period_ms: u64::from(cfg.nodes.t_probe_s.max(1)) * 1000,
        vin_min_mv: cfg.nodes.vin_min_mv,
        vin_max_mv: cfg.nodes.vin_max_mv,
    };
    if next.probes == live.probes
        && next.probe_period_ms == live.probe_period_ms
        && next.vin_min_mv == live.vin_min_mv
        && next.vin_max_mv == live.vin_max_mv
    {
        return;
    }
    *live = next;
}

/// The flash writes of the commit-confirm cycle, made before the ack goes
/// out so that it can say when one failed (ADR 0001 component 6).
///
/// - A section that could not be staged goes back to what it was in `cfg`,
///   the dispatcher's working copy, so it is not made live either: with
///   nothing staged there would be no deadline to take it back.
/// - A confirm runs through exactly the API's own path, so an MQTT and an
///   HTTPS confirm promote the same slots and run the same switch hooks.
fn store_before_ack(
    platform: &Arc<Platform>,
    cfg: &mut granite_core::config::Config,
    before: &granite_core::config::Config,
    cmd: &Command,
    out: &mut granite_core::dispatch::Dispatched,
) {
    let mut failed: Vec<String> = Vec::new();
    out.effects.retain(|effect| match effect {
        SideEffect::StageSection(section) => {
            let staged = cfg
                .section_json(*section)
                .map_err(|e| e.to_string())
                .and_then(|json| {
                    let window_s = cfg.net.t_confirm_s;
                    platform::api_impl::stage(platform, *section, &json, window_s)
                });
            let Err(e) = staged else {
                return true;
            };
            log::error!("config: {section} could not be staged: {e}");
            if let Err(e) = before
                .section_json(*section)
                .and_then(|json| cfg.set_section_json(*section, &json))
            {
                log::error!("config: {section} could not be put back: {e}");
            }
            failed.push(format!(
                "{section} could not be staged and was not applied: {e}"
            ));
            false
        }
        SideEffect::ConfirmStaged => {
            match platform::api_impl::confirm_staged(platform) {
                Ok(true) => {
                    log::warn!("config: confirmed over the command channel");
                    platform.publish(config_event_all("confirmed"));
                }
                // The window passed since the dispatcher looked.
                Ok(false) => failed.push(String::from("nothing is staged")),
                Err(e) => failed.push(e),
            }
            false
        }
        _ => true,
    });
    if !failed.is_empty() {
        out.reply = Reply::err(&cmd.id, failed.join("; "));
    }
}

/// Carry out one dispatcher side effect. `cfg` is the dispatcher's working
/// copy, which already has the change the effect is about.
fn apply_effect(
    platform: &Arc<Platform>,
    cfg: &granite_core::config::Config,
    cmd: &Command,
    effect: SideEffect,
) {
    match effect {
        SideEffect::SaveSection(section) => {
            match platform.store.lock() {
                Ok(mut store) => match store.save_section(cfg, section) {
                    Ok(()) => {
                        log::info!("config: {section} saved");
                        platform.publish(config_event(section, "set", None));
                    }
                    Err(e) => log::error!("config: {section} could not be saved: {e}"),
                },
                Err(_) => log::error!("config: the store is locked; {section} not saved"),
            }
        }
        SideEffect::StageSection(section) => {
            // In its slot already, with the deadline running
            // ([`store_before_ack`]).
            log::warn!(
                "config: {section} staged; confirm within {} s or the stored value comes back",
                cfg.net.t_confirm_s
            );
            platform.publish(config_event(section, "staged", None));
            match section {
                // The net section is the one that can cut the session, so
                // it is applied live with the confirm timer running.
                Section::Net => platform.net.apply(&cfg.net),
                // A switch section is applied by the switch worker,
                // which reads that switch, plans and applies the ops
                // without saving, and keeps the snapshot a revert goes
                // back to (ADR 0006 components 18 and 26).
                // It is told once the shared configuration has the
                // section (the caller's `staged_switches`).
                Section::Switch | Section::Switch2 => {}
                // mqtt and sec are applied live by their owners: the MQTT
                // worker rebuilds its client when the live section stops
                // matching it (mqtt::supervise) and the config watcher
                // pushes sec.modbus into the Modbus supervisor. This
                // thread has the staged value in its working copy and
                // pushes it into the live config a few lines further on,
                // so both see it within their refresh period. A new device
                // certificate is the exception: the HTTPS server cannot
                // swap its TLS config, so that one waits for a reboot.
                _ => log::warn!(
                    "config: {section} is staged and applied live; confirm promotes it, the \
                     deadline puts the stored value back (a new device certificate needs a \
                     reboot either way)"
                ),
            }
        }
        SideEffect::Reboot => platform::planned_reboot("command"),
        SideEffect::FactoryReset => match platform.store.lock() {
            Ok(mut store) => store.factory_reset(),
            Err(_) => platform::planned_reboot("factory_reset_locked"),
        },
        SideEffect::Ota { url, sha256 } => {
            let platform = Arc::clone(platform);
            let refused = (Arc::clone(&platform), cmd.id.clone());
            let id = cmd.id.clone();
            let spawned = platform::spawn(c"ota-pull", 10240, move || {
                let ca = platform.config().mqtt.ca_pem;
                // No web sessions while the image comes in (ADR 0001
                // component 27). A pull that works reboots; one that
                // fails starts the servers again below.
                let paused = http::pause();
                let pulled = platform::ota::pull(&url, &sha256, &ca);
                if pulled.is_err() && paused {
                    http::resume();
                }
                match pulled {
                    Ok(written) => {
                        platform.publish(Event::new(
                            platform::now_ms(),
                            EventKind::Ota {
                                phase: String::from("verified"),
                                progress: Some(100),
                                detail: Some(format!(
                                    "{} bytes into {}",
                                    written.len, written.slot
                                )),
                            },
                        ));
                        platform::ota::reboot_into_new_image();
                    }
                    // Turned down before it began, because another update or
                    // a switch read holds the memory. An `ota failed` event
                    // names no command, so it would read as the end of the
                    // update that is running; this one goes by its id.
                    Err(e @ platform::ota::OtaError::Busy(_)) => {
                        log::warn!("ota pull {id} refused: {e}");
                        platform.publish(ota_refused(&id, e.to_string()));
                    }
                    Err(e) => {
                        log::error!("ota pull failed: {e}");
                        platform.publish(Event::new(
                            platform::now_ms(),
                            EventKind::Ota {
                                phase: String::from("failed"),
                                progress: None,
                                detail: Some(e.to_string()),
                            },
                        ));
                    }
                }
            });
            if let Err(e) = spawned {
                log::error!("ota: pull thread could not start: {e}");
                let (platform, id) = refused;
                platform.publish(ota_refused(&id, format!("the update could not start: {e}")));
            }
        }
        // Done before the ack went out ([`store_before_ack`]).
        SideEffect::ConfirmStaged => {}
        // The same revert the API does. After the ack, because one of
        // `net` restarts the board.
        SideEffect::RevertStaged => {
            if platform::api_impl::revert_staged(platform) {
                log::warn!("config: reverted over the command channel");
                platform.publish(config_event_all("reverted"));
            } else {
                // The window passed between the ack and here.
                log::warn!("config: nothing was staged any more, so nothing was reverted");
            }
        }
        SideEffect::Switch(request) => {
            // The dispatcher never talks to the switch itself: the
            // worker is the only thread that may (ADR 0006 component
            // 17), and it answers through events, not through the ack
            // this command already got.
            if !switch::submit(request) {
                log::error!("switch: the worker is not running; the command was dropped");
            }
        }
        SideEffect::ProbeScan => {
            // Bench test of the dispatcher's task-watchdog subscription.
            #[cfg(feature = "dispatcher-hang-test")]
            dispatcher_hang();
            // The sense task owns the bus; it walks it on its next tick
            // and logs what it found. The result shows in `state.probes`.
            PROBE_SCAN.store(true, Ordering::Relaxed);
        }
        // The command loop does this one itself, before the ack goes
        // out: it is the only place that holds the plane link.
        SideEffect::ReadPlaneLog { .. } => {}
    }
}

/// Have the switch worker apply a staged section.
fn submit_staged(which: SwitchId) {
    if !switch::submit(SwitchRequest::new(which, SwitchVerb::Staged)) {
        log::error!(
            "config: the switch worker is not running, so the staged {} section was not applied",
            which.key()
        );
    }
}

/// The sense task (ADR component 4): the dry inputs, the TMP1075, VIN
/// and the DS18B20 bus, all landing in the one [`Observed`] snapshot.
///
/// This lives in `main.rs` because it is integration, not hardware: every
/// call below is the hardware layer's public API and every write goes to
/// the shared snapshot the rule engine and the publishers read.
fn start_sense(
    platform: Arc<Platform>,
    mut dry_inputs: hw::dry::DryGpio,
    mut probes: hw::probes::OneWireProbes,
    mut board_temp: hw::tmp1075::Tmp1075,
    mut vin: hw::vin::Vin,
    faults: Arc<AtomicU16>,
) {
    let spawned = platform::spawn(c"sense", 6144, move || {
        // Probe list: the configured ROM ids if there are any, else
        // whatever the bus reports. A missing probe is reported, not
        // an error (ADR component 4).
        let cfg = platform.config();
        let mut roms: Vec<(u64, String)> = cfg
            .nodes
            .probes
            .iter()
            .filter_map(|p| {
                granite_core::hal::rom_id_from_hex(&p.rom).map(|rom| (rom, p.name.clone()))
            })
            .collect();
        // True while the list came from the configuration: only a
        // probe an operator asked for can go missing (fault bit 2).
        let mut configured = !roms.is_empty();
        // What the bus reported at boot, kept so a configuration that
        // loses its probe list falls back to it without a rescan.
        let mut scanned: Vec<u64> = Vec::new();
        if roms.is_empty() {
            match probes.scan() {
                Ok(found) => {
                    log::info!("probes: {} on the bus", found.len());
                    scanned = found;
                    roms = scanned
                        .iter()
                        .map(|rom| (*rom, granite_core::hal::rom_id_hex(*rom)))
                        .collect();
                }
                Err(e) => log::warn!("probes: bus scan failed: {e}"),
            }
        }
        let mut probe_period_ms = u64::from(cfg.nodes.t_probe_s.max(1)) * 1000;
        let mut vin_min_mv = cfg.nodes.vin_min_mv;
        let mut vin_max_mv = cfg.nodes.vin_max_mv;
        // Where apply_config leaves a change to any of the four.
        let mut cfg_generation = SENSE_CFG.lock().map(|c| c.generation).unwrap_or(0);
        let mut last_probe_ms = 0u64;
        let mut last_scan_ms = platform::now_ms();
        let mut vin_warned = false;
        drop(cfg);

        // Watched from here, after the one-off bus scan.
        platform::watch_this_thread("sense");
        loop {
            platform::feed_task_watchdog();
            let now = platform::now_ms();

            // Pick up a `nodes` save: probe names and ROM ids, the
            // probe period and the VIN window all apply here, no
            // reboot (the trim is picked up by hw::vin itself).
            if let Ok(live) = SENSE_CFG.lock()
                && live.generation != cfg_generation
            {
                cfg_generation = live.generation;
                probe_period_ms = live.probe_period_ms;
                vin_min_mv = live.vin_min_mv;
                vin_max_mv = live.vin_max_mv;
                configured = !live.probes.is_empty();
                roms = if configured {
                    live.probes.clone()
                } else {
                    scanned
                        .iter()
                        .map(|rom| (*rom, granite_core::hal::rom_id_hex(*rom)))
                        .collect()
                };
                drop(live);
                log::info!(
                    "sense: {} probe(s) every {} ms, vin window {}..{} mV",
                    roms.len(),
                    probe_period_ms,
                    vin_min_mv,
                    vin_max_mv
                );
            }

            // Walk the bus again: on request, or now and then while the
            // list comes from the bus. A configured list is left alone;
            // the scan is still logged so an operator can read ROM ids.
            //
            // Neither a scan nor a read while a firmware image is being
            // written: the flash writes delay the interrupts the 1-wire
            // timing hangs on, a read then fails its CRC (seen at the
            // start of four pulls out of five, 2026-11-17) and a
            // configured probe would raise the "probe missing" fault
            // for nothing. The last values stand; the read is made as
            // soon as the image is in.
            let flashing = platform::mem::image_coming_in();
            let asked = !flashing && PROBE_SCAN.swap(false, Ordering::Relaxed);
            if asked
                || (!flashing
                    && !configured
                    && now.saturating_sub(last_scan_ms) >= PROBE_RESCAN_MS)
            {
                last_scan_ms = now;
                platform::feed_task_watchdog();
                match probes.scan() {
                    Ok(found) => {
                        if asked || found != scanned {
                            let ids: Vec<String> =
                                found.iter().map(|r| granite_core::hal::rom_id_hex(*r)).collect();
                            log::info!("probes: {} on the bus [{}]", found.len(), ids.join(", "));
                        }
                        scanned = found;
                        if !configured {
                            roms = scanned
                                .iter()
                                .map(|rom| (*rom, granite_core::hal::rom_id_hex(*rom)))
                                .collect();
                        }
                        // Read the new list now rather than a period later.
                        last_probe_ms = 0;
                    }
                    Err(e) => log::warn!("probes: bus scan failed: {e}"),
                }
            }

            let dry = dry_inputs.read_dry().ok();
            let temp = board_temp.read_centi_c().ok();
            let mv = vin.read_mv().ok();

            let read_probes =
                !flashing && now.saturating_sub(last_probe_ms) >= probe_period_ms;
            let probe_obs: Option<Vec<ProbeObs>> = if read_probes {
                last_probe_ms = now;
                Some(
                    roms.iter()
                        .map(|(rom, name)| {
                            // A conversion is up to 750 ms; eight
                            // probes must not add up to a timeout.
                            platform::feed_task_watchdog();
                            ProbeObs {
                                rom: *rom,
                                name: name.clone(),
                                centi_c: probes.read(*rom).ok(),
                                ts_ms: now,
                            }
                        })
                        .collect(),
                )
            } else {
                None
            };

            // Modbus fault bit 2: a probe the configuration names did
            // not answer this cycle. A list that came from the bus
            // scan cannot go missing, so it never sets the bit.
            if let Some(list) = &probe_obs {
                let missing = configured && list.iter().any(|p| p.centi_c.is_none());
                if missing {
                    faults.fetch_or(fault_bits::PROBE_MISSING, Ordering::Relaxed);
                } else {
                    faults.fetch_and(!fault_bits::PROBE_MISSING, Ordering::Relaxed);
                }
            }
            // Modbus fault bit 3: the input voltage is outside the
            // window from the `nodes` section. A VIN the ADC could not read
            // is not "out of window"; that is bit 1's territory.
            let vin_bad = mv.is_some_and(|mv| {
                granite_core::config::vin_out_of_window(mv, vin_min_mv, vin_max_mv)
            });
            if vin_bad {
                faults.fetch_or(fault_bits::VIN, Ordering::Relaxed);
                if !vin_warned {
                    vin_warned = true;
                    log::warn!(
                        "vin {} mV is outside {}..{} mV",
                        mv.unwrap_or(0),
                        vin_min_mv,
                        vin_max_mv
                    );
                }
            } else {
                faults.fetch_and(!fault_bits::VIN, Ordering::Relaxed);
                vin_warned = false;
            }

            if let Ok(mut observed) = platform.observed.write() {
                observed.dry_in = Stamped::new(dry, now);
                observed.board_temp = Stamped::new(temp, now);
                observed.vin_mv = Stamped::new(mv, now);
                if let Some(probes) = probe_obs {
                    observed.probes = probes;
                }
            }
            thread::sleep(SENSE_TICK);
        }
    });
    if let Err(e) = spawned {
        log::error!("sense thread could not start: {e}");
    }
}

/// The config watcher: the one place where a saved configuration becomes
/// a running (or stopped) server, plus the status page's MQTT box.
///
/// Two jobs, each too small for a thread of its own:
///
/// - `sec.modbus` into [`modbus::ModbusHandle::set_config`], so enabling
///   the server or editing its allow-list takes effect within
///   [`CONFIG_WATCH`] plus [`modbus::POLL`] and never needs a reboot.
///   Hooking the HTTP layer's save path would have been one call site,
///   but it would only catch the HTTP one: the same section is saved by a
///   `config_set` over MQTT and promoted by a confirm. Polling the live
///   config catches all of them, which is how `mqtt.rs` re-reads its own
///   section too (`mqtt::CONFIG_REFRESH`).
/// - the broker state the status page reads: the MQTT worker owns the
///   session and publishes the bit through [`mqtt::connected`], but it
///   never sees [`Platform::mqtt`], which is what `/api/v1/status`
///   answers from.
///
/// It also keeps the two Modbus fault bits that belong to no single task
/// (`mqtt_down`, `ota_pending`) current.
///
/// `try_config`, never `config()`: an HTTP request holds the config write
/// guard for its whole life (see [`dispatcher`]).
fn start_config_watch(
    platform: Arc<Platform>,
    modbus: Option<modbus::ModbusHandle>,
    faults: Arc<AtomicU16>,
) {
    // 8 KB, not 4: this thread also parses a stored config section back
    // into the live configuration when a staged one is reverted, and
    // serde_json wants room for that.
    let spawned = platform::spawn(c"config-watch", 8192, move || {
        let mut last: Option<granite_core::config::ModbusCfg> = None;
        loop {
            if let Some(cfg) = platform.try_config() {
                if last.as_ref() != Some(&cfg.sec.modbus) {
                    if let Some(handle) = modbus.as_ref() {
                        handle.set_config(&cfg.sec.modbus);
                    }
                    last = Some(cfg.sec.modbus.clone());
                }

                let connected = mqtt::connected();
                let mut status = platform.mqtt_status();
                status.enabled = cfg.mqtt.enabled;
                status.connected = connected;
                status.broker = if cfg.mqtt.host.is_empty() {
                    String::new()
                } else {
                    format!("{}:{}", cfg.mqtt.host, cfg.mqtt.port)
                };
                platform.set_mqtt_status(status);

                let mut set = 0u16;
                let mut clear = 0u16;
                if cfg.mqtt.enabled && !connected {
                    set |= fault_bits::MQTT_DOWN;
                } else {
                    clear |= fault_bits::MQTT_DOWN;
                }
                if platform::ota::ota_state() == platform::ota::OtaState::Pending {
                    set |= fault_bits::OTA_PENDING;
                } else {
                    clear |= fault_bits::OTA_PENDING;
                }
                faults.fetch_or(set, Ordering::Relaxed);
                faults.fetch_and(!clear, Ordering::Relaxed);
            }

            // The one staged-section deadline (ADR component 6). `net`
            // reverts by rebooting into the stored configuration -
            // the live interface was already changed, so nothing else
            // is sure. `mqtt` and `sec` only need their stored section
            // back in the live config: the MQTT worker rebuilds its
            // client and the Modbus supervisor rebinds, both within
            // one refresh, and no node loses power for a broker typo.
            //
            // The restores are carried out here because this thread holds
            // no guard: the API cannot take the config lock it is already
            // holding (see platform::api_impl). One that finds the guard
            // busy comes back on the next pass.
            let restore = platform::api_impl::tick(&platform);
            if !restore.is_empty() {
                restore_live_sections(&platform, &restore);
            }

            thread::sleep(CONFIG_WATCH);
        }
    });
    if let Err(e) = spawned {
        log::error!("config watch thread could not start: {e}");
    }
}

/// Put the *stored* value of these sections back into the live
/// configuration, which is how a `mqtt` or `sec` revert works: no reboot,
/// the owning task notices on its next refresh (ADR component 6).
///
/// Does nothing when the config guard is busy; the caller is told again.
/// Only the config-watch thread calls this: an HTTP request holds that guard
/// for its whole lifetime.
fn restore_live_sections(platform: &Arc<Platform>, sections: &[(Section, Why)]) {
    // NVS first, so the config guard is held for the write and nothing
    // else.
    let mut stored: Vec<(Section, Why, String)> = Vec::new();
    match platform.store.lock() {
        Ok(mut store) => {
            for (section, why) in sections {
                let json = store
                    .get_str(granite_core::config::CONFIG_NAMESPACE, section.key())
                    .unwrap_or(None)
                    // Nothing stored means the default is what was
                    // running, and every section is `#[serde(default)]`.
                    .unwrap_or_else(|| String::from("{}"));
                stored.push((*section, *why, json));
            }
        }
        Err(_) => return,
    }

    let Ok(mut live) = platform.config.try_write() else {
        return;
    };
    stored.retain(|(section, _, json)| {
        // Staged again since: the live value is the new one, and it stays.
        if !platform::api_impl::is_restoring(*section) {
            return false;
        }
        match live.set_section_json(*section, json) {
            Ok(()) => log::warn!("config: {section} restored from the stored value"),
            Err(e) => log::error!("config: {section} could not be restored: {e}"),
        }
        platform::api_impl::restored(*section);
        true
    });
    live.normalise();
    drop(live);
    for (section, why, _) in &stored {
        platform.publish(config_event(
            *section,
            "reverted",
            Some(String::from(why.as_str())),
        ));
    }
}

/// The fault pattern, in a build that has an LED able to show one.
///
/// ADR 0001 fixes four meanings for the plain GPIO1 LED and "a fault is
/// present" is not one of them, so the pattern is only ever selected in
/// an image that also carries the RGB mirror, which paints it red. The
/// signal itself is nothing new: the `faults` word is the one the sense
/// thread and the config watcher already keep for Modbus input register
/// 13.
#[cfg(feature = "rgb-led")]
fn fault_pattern(faults: &AtomicU16) -> Option<LedPattern> {
    hw::rgb::for_faults(faults)
}

#[cfg(not(feature = "rgb-led"))]
fn fault_pattern(_faults: &AtomicU16) -> Option<LedPattern> {
    None
}

/// Drive the status LED from the ADR's pattern table (component 13).
fn start_led(platform: Arc<Platform>, mut led: hw::led::LedHandle, faults: Arc<AtomicU16>) {
    let spawned = platform::spawn(c"led-pattern", 3072, move || {
        let mut last = None;
        loop {
            let net = platform.net.status();
            let want = if let Some(fault) = fault_pattern(&faults) {
                fault
            } else if platform::ota::ota_state() == platform::ota::OtaState::Pending {
                LedPattern::OtaPending
            } else if !net.link {
                LedPattern::NoLink
            } else {
                LedPattern::Heartbeat
            };
            // A press takes the LED solid, and the actuator owns that;
            // only change the pattern when it is not pressing.
            if last != Some(want) && led.pattern() != LedPattern::Busy {
                if let Err(e) = led.set(want) {
                    log::error!("status led: {e}");
                }
                last = Some(want);
            }
            thread::sleep(Duration::from_millis(500));
        }
    });
    if let Err(e) = spawned {
        log::error!("led pattern thread could not start: {e}");
    }
}

fn config_event(section: Section, change: &str, detail: Option<String>) -> Event {
    Event::new(
        platform::now_ms(),
        EventKind::Config {
            section: Some(section),
            change: change.to_string(),
            detail,
        },
    )
}

/// An `ota` command that never started an update.
fn ota_refused(id: &str, error: String) -> Event {
    Event::new(
        platform::now_ms(),
        EventKind::ActionFailed {
            id: String::from(id),
            node: None,
            action: granite_core::msg::CommandKind::Ota,
            error,
            outcome: granite_core::msg::Outcome::Refused,
            code: None,
            latch: None,
            hard_cut: false,
            rail_cut: false,
        },
    )
}

/// A config event about the whole document rather than one section:
/// what a confirm or a revert over any transport publishes, the same
/// shape the HTTP routes use (`section: null`).
fn config_event_all(change: &str) -> Event {
    Event::new(
        platform::now_ms(),
        EventKind::Config {
            section: None,
            change: change.to_string(),
            detail: None,
        },
    )
}

/// `dispatcher-hang-test`: never return, without feeding the watchdog.
#[cfg(feature = "dispatcher-hang-test")]
fn dispatcher_hang() {
    log::warn!("dispatcher-hang-test: hanging the dispatcher; the task watchdog has to reset");
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
