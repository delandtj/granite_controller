//! The block-switch worker (ADR 0006 components 17, 18 and 26).
//!
//! One thread owns the clients and therefore every byte that goes to a
//! switch. It talks to the rest of the firmware the way the MQTT worker
//! does: it reads the live configuration, writes the `switch` part of
//! the [`Observed`] snapshot, publishes events on the bus, and takes
//! requests on a channel. It never touches the actuator, the plane link
//! or the dispatcher, and it is the only thread that blocks on the
//! switch's slow web server (400 ms a page).
//!
//! ### Two switches, one thread
//!
//! A controller that serves two blocks has two block switches, the
//! `switch` and `switch2` sections (ADR 0006 component 26). The thread
//! holds one [`Unit`] per switch and serves them in turn, so requests to
//! the two never overlap and one 12 KB page buffer, allocated once when
//! the thread starts, serves both (ADR 0001 component 27). A switch
//! that does not answer delays the other by one request timeout per
//! attempt; the backoff spaces the attempts. Everything per switch is
//! per switch: client, profile, pairing, own port, drift, snapshot,
//! reachability, password. The faults are shared, raised while either
//! switch has the condition and cleared when neither has.
//!
//! ### The schedule
//!
//! | What | Page | Period |
//! |---|---|---|
//! | link state and counters | `port.cgi?page=stats` | `poll.stats_s` (5 s) |
//! | port speed and duplex | `port.cgi` | on a link change |
//! | health | `info.cgi` | `poll.info_s` (60 s) |
//! | MAC table | `mac.cgi` walk | `poll.mac_s` (120 s) and on a link change |
//! | drift | the configuration pages | `poll.drift_s` (10 min) |
//! | counters topic | - | `poll.counters_s` (60 s) |
//!
//! ### Reconcile, and the invariant
//!
//! A staged switch section is applied **without saving**: the switch's
//! flash keeps the last confirmed configuration, so a reboot of the
//! switch is always a valid way back. On a confirm the worker saves; on
//! a revert it plans from the current state back to the state it read
//! before the window's first write and, only if that cannot be done or
//! does not verify, reboots the switch. A save or a revert that fails is
//! tried again. The state machine is `granite_core::switch::window`, and
//! it is also what stops the drift enforcement and the `switch_save`
//! verb from saving something unconfirmed.
//!
//! ### Which switch it is talking to
//!
//! Every `info.cgi` resolves the (model, firmware) pair against the
//! profile table (ADR 0006 component 24). A `verified` row is what
//! allows writes; no row at all, or a `read_only` row, is polled and
//! published while its pages parse and never written
//! (`switch_fw_unknown`, Modbus fault bit 9). The row's layout is what
//! the parsers, the planner and the published summary use from then on;
//! before the first `info.cgi`, and for a switch without a row, that is
//! the widest layout in the table.
//!
//! ### Read-only by default
//!
//! With `manage` false the worker polls and publishes and writes
//! nothing: the only POSTs it sends are the login and the MAC table's
//! paging, which moves the table's view and no configuration.

pub mod client;

use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use granite_core::config::{Config, SwitchCfg, SwitchId};
use granite_core::dispatch::{SwitchRequest, SwitchVerb};
use granite_core::modbus_map::fault_bits;
use granite_core::msg::{Event, switch_event};
use granite_core::observed::Observed;
use granite_core::switch::bind::{self, Action, BindEvent, Binder};
use granite_core::switch::mgmt;
use granite_core::switch::model::{PortStats, SwitchState, same_mac};
use granite_core::switch::obs::SwitchObs;
use granite_core::switch::plan::{self, Protected};
use granite_core::switch::profile::{self, Layout, Profile};
use granite_core::switch::reach::{
    self, Link, Page, Reach, ReachAction, ReachEvent, WriteBlock,
};
use granite_core::switch::window::{self, Window, WindowAction, WindowEvent};
use granite_core::switch::{counters, plan::Op};

use client::{ClientError, PageBuf, SwitchClient};

/// Worker loop period: short enough that a request on the channel is
/// picked up quickly, long enough to be invisible next to a 400 ms page.
const TICK: Duration = Duration::from_millis(200);

/// A page that did not parse is read again this soon \[ms\]: until it
/// does, nothing may be written.
const BAD_PAGE_RETRY_MS: u64 = 60_000;

/// How often the node-to-port map is judged \[ms\] (ADR 0006
/// component 22). Independent of the polls: a power action's window
/// closes on time even when no page was read.
const BIND_CHECK_MS: u64 = 1_000;

/// MAC table pages the walk reads at most: 30 rows each, so this is
/// 300 entries, well past the 8 nodes plus the uplink of a block.
const MAC_PAGES: u32 = 10;

/// A switch up for less than this right after it was asked to reboot did
/// so \[s\].
const REBOOTED_WITHIN_S: u32 = 60;

/// Thread name and stack. It parses pages and serialises JSON. 10 KB
/// was 83 % used after two minutes and overflowed in the MAC table
/// walk on 2026-11-17; 16 KB leaves room for the deepest path.
const THREAD: &core::ffi::CStr = c"switch";
const STACK: usize = 16_384;

/// What each switch would set in the Modbus fault word on its own. The
/// word itself gets the union, so a shared fault bit is raised while
/// either switch has the condition and cleared when neither has (ADR
/// 0006 component 26).
static FAULT_SHADOW: [AtomicU16; 2] = [AtomicU16::new(0), AtomicU16::new(0)];

/// The fault bits the two switches share.
const SWITCH_FAULTS: u16 = fault_bits::SWITCH_UNREACHABLE | fault_bits::SWITCH_UNSUPPORTED;

/// Where a request to the worker goes. Set once, when the worker
/// starts: the dispatcher's side effect, the HTTP API's confirm and the
/// config watcher's revert all reach the worker through this and none
/// of them has a handle. The request itself says which switch it is for.
static REQUESTS: Mutex<Option<Sender<SwitchRequest>>> = Mutex::new(None);

/// The power actions the controller made that no unit has seen yet
/// (ADR 0006 component 22).
///
/// The main task owns the plane client and therefore knows when a node
/// was powered; the switch worker owns the link state. This is the only
/// thing between them, and it is one list for both switches: a node
/// belongs to one block, but which block is exactly what the binding
/// finds out, so both units are told about every action.
static ACTIONS: Mutex<Vec<Action>> = Mutex::new(Vec::new());

/// Actions kept while the worker has not picked them up. A block has
/// 8 nodes and the worker drains this every 200 ms; past this the
/// oldest are dropped rather than grown into.
const ACTIONS_MAX: usize = 16;

/// The nodes each switch has bound. Read by the *other* unit: a
/// controller with two switches sees every action on both, so a node
/// that bound on one switch is no evidence against the other
/// (ADR 0006 component 26). Only the worker thread touches either
/// side, so the lock never waits.
static BOUND: [Mutex<Vec<granite_core::NodeId>>; 2] =
    [Mutex::new(Vec::new()), Mutex::new(Vec::new())];

/// The counters payload waiting to be published, per switch. The MQTT
/// worker owns the broker session, so the switch worker leaves the
/// payload here and MQTT picks it up on its next pass (ADR 0006
/// components 21 and 26, `.../switch/counters` and
/// `.../switch2/counters`).
static COUNTERS: [Mutex<Option<String>>; 2] = [Mutex::new(None), Mutex::new(None)];

/// Hand a request to the worker. False when no worker is running, which
/// is what a caller reports as "the switch worker is not there".
pub fn submit(request: SwitchRequest) -> bool {
    let Ok(guard) = REQUESTS.lock() else {
        return false;
    };
    match guard.as_ref() {
        Some(tx) => tx.send(request).is_ok(),
        None => false,
    }
}

/// Tell the worker about a node power change the controller made
/// (ADR 0006 component 22).
///
/// Called for every finished node job that moved power, whoever asked
/// for it: a command, a rule or the boot policy. Cheap and never
/// blocking on the switch - the worker picks it up on its next tick.
pub fn note_node_action(action: Action) {
    let Ok(mut queue) = ACTIONS.lock() else {
        return;
    };
    if queue.len() >= ACTIONS_MAX {
        queue.remove(0);
    }
    queue.push(action);
}

/// Take the power actions nobody has seen yet.
fn take_actions() -> Vec<Action> {
    match ACTIONS.lock() {
        Ok(mut queue) if !queue.is_empty() => core::mem::take(&mut *queue),
        _ => Vec::new(),
    }
}

/// True when the *other* switch has this node bound.
fn bound_elsewhere(which: SwitchId, node: granite_core::NodeId) -> bool {
    BOUND[1 - which.index()]
        .lock()
        .is_ok_and(|nodes| nodes.contains(&node))
}

/// True when the *other* switch has bound anything at all.
fn anything_bound_elsewhere(which: SwitchId) -> bool {
    BOUND[1 - which.index()]
        .lock()
        .is_ok_and(|nodes| !nodes.is_empty())
}

/// Take the counters payload the worker last built for this switch, if
/// it has not been published yet. Called by the MQTT worker.
pub fn take_counters(which: SwitchId) -> Option<String> {
    COUNTERS[which.index()]
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
}

/// What the worker is handed. Mirrors `mqtt::MqttCtx`: closures for the
/// live configuration and the secrets, the shared snapshot, the event
/// bus and the fault word. Shared by the two per-switch units, so the
/// closures have to be callable from the worker thread.
pub struct SwitchCtx {
    /// The live configuration, re-read every tick that needs it.
    pub config: Box<dyn Fn() -> Config + Send + Sync>,
    /// The login password of one switch out of the secrets namespace.
    pub password: Box<dyn Fn(SwitchId) -> String + Send + Sync>,
    /// True while the live section of one switch is not the confirmed
    /// one: staged, or given up and not restored yet.
    pub unsettled: Box<dyn Fn(SwitchId) -> bool + Send + Sync>,
    /// The snapshot the worker writes `switch` and `switch2` into.
    pub observed: Arc<RwLock<Observed>>,
    /// Where events go.
    pub events: Box<dyn Fn(Event) + Send + Sync>,
    /// The Modbus fault word.
    pub faults: Arc<AtomicU16>,
    /// The controller's own Ethernet MAC, `aa:bb:cc:dd:ee:ff`. The port
    /// it shows up on in a switch's table is the one the controller
    /// is reached through, and therefore protected.
    pub own_mac: String,
}

/// The running worker. Dropping it stops the thread.
pub struct SwitchHandle {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl SwitchHandle {
    /// Stop the worker and wait for it.
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for SwitchHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Start the worker.
///
/// Started whatever the configuration says, like the MQTT worker: it
/// idles on the configuration and starts polling as soon as a section
/// says it may, so enabling a switch needs no reboot.
pub fn start(ctx: SwitchCtx) -> anyhow::Result<SwitchHandle> {
    let (tx, rx) = channel::<SwitchRequest>();
    if let Ok(mut slot) = REQUESTS.lock() {
        *slot = Some(tx);
    }
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let join = crate::platform::spawn(THREAD, STACK, move || {
        Worker::new(Arc::new(ctx)).run(&rx, &worker_stop);
    })?;
    Ok(SwitchHandle {
        stop,
        join: Some(join),
    })
}

/// The thread: one unit per switch, served in turn.
struct Worker {
    units: [Unit; 2],
    /// The one page buffer, allocated here when the worker starts and
    /// handed to every request of both switches (ADR 0001 component
    /// 27). They are served in turn, so one buffer is all it takes.
    page: PageBuf,
}

impl Worker {
    fn new(ctx: Arc<SwitchCtx>) -> Self {
        Worker {
            units: [
                Unit::new(Arc::clone(&ctx), SwitchId::One),
                Unit::new(ctx, SwitchId::Two),
            ],
            page: PageBuf::new(),
        }
    }

    fn run(mut self, rx: &Receiver<SwitchRequest>, stop: &AtomicBool) {
        crate::platform::watch_this_thread("switch");
        log::info!("switch worker started");
        while !stop.load(Ordering::Relaxed) {
            // Once per loop, as before: a request step feeds it again
            // from inside the client (ADR 0006 component 26 keeps the
            // watchdog as it was).
            crate::platform::feed_task_watchdog();
            for unit in self.units.iter_mut() {
                unit.refresh_config();
            }
            // The node power changes the controller made since the
            // last tick: both units are told, and each one judges
            // against its own switch's link state (ADR 0006 component
            // 22).
            for action in take_actions() {
                for unit in self.units.iter_mut() {
                    unit.note_action(action.clone());
                }
            }
            // Requests are taken even while a switch is not polled,
            // so a command gets an answer either way.
            loop {
                match rx.try_recv() {
                    Ok(request) => {
                        self.units[request.which.index()].handle(request.verb, &mut self.page);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }
            // In turn: the second switch's pass starts when the first
            // one's is done, so two slow web servers never overlap.
            //
            // Nothing special about a firmware image coming in any
            // more: every request takes the memory gate first and
            // simply does not get it while an update holds it (ADR
            // 0001 component 27, which replaces the special case of
            // ADR 0006 component 17). The deadlines are late when it
            // is over.
            for unit in self.units.iter_mut() {
                if unit.cfg.should_poll() {
                    unit.poll(&mut self.page);
                }
            }
            thread::sleep(TICK);
        }
        log::info!("switch worker stopped");
    }
}

/// Everything the worker remembers about one switch between ticks.
struct Unit {
    ctx: Arc<SwitchCtx>,
    /// Which switch this is: the section it reads, the log prefix, the
    /// slot in `state` and the number its events carry.
    which: SwitchId,
    cfg: SwitchCfg,
    client: Option<SwitchClient>,
    /// What the switch last read as.
    state: SwitchState,
    /// The previous counter read and when it was taken.
    last_stats: Option<(Vec<PortStats>, u64)>,
    /// The uptime of the last `info.cgi`, to spot a reboot.
    last_uptime_s: u32,
    /// Whether it answers and whether it may be written to. The fault
    /// bits and the published flags are read off this.
    reach: Reach,
    /// Which port the controller's own MAC is on, when it was seen.
    own_port: Option<u8>,
    /// What differs from the desired state.
    drift: Vec<String>,
    /// The ports that carry VLAN 1 and are neither the uplink nor the
    /// controller's own port (ADR 0006 component 25). Report only.
    mgmt_exposed: Vec<u8>,
    /// Which node sits on which port of *this* switch, as the
    /// controller's own power actions proved it (ADR 0006 component
    /// 22). RAM only, rebuilt by normal operation.
    binder: Binder,
    /// The confirm window: what is on the switch and not in its flash,
    /// and how to take it back (ADR 0006 component 18).
    window: Window,
    last_reconcile_ms: u64,
    /// The profile row the switch resolved to, `None` while `info.cgi`
    /// has not been read or the unit has no row (ADR 0006 component
    /// 24).
    profile: Option<&'static Profile>,
    /// The layout everything is read and planned with: the row's, or
    /// the widest in the table while no row is resolved.
    layout: &'static Layout,
    /// The uplink port the layout has not got, once it was logged.
    uplink_warned: Option<u8>,
    /// Deadlines, in monotonic milliseconds.
    next_bind_ms: u64,
    next_stats_ms: u64,
    next_info_ms: u64,
    next_mac_ms: u64,
    next_drift_ms: u64,
    next_counters_ms: u64,
}

impl Unit {
    fn new(ctx: Arc<SwitchCtx>, which: SwitchId) -> Self {
        let cfg = (ctx.config)().switch_cfg(which).clone();
        Unit {
            ctx,
            which,
            cfg,
            client: None,
            state: SwitchState::default(),
            last_stats: None,
            last_uptime_s: 0,
            reach: Reach::off(),
            own_port: None,
            drift: Vec::new(),
            mgmt_exposed: Vec::new(),
            binder: Binder::new(),
            window: Window::Clean,
            last_reconcile_ms: 0,
            profile: None,
            layout: Layout::widest(),
            uplink_warned: None,
            next_bind_ms: 0,
            next_stats_ms: 0,
            next_info_ms: 0,
            next_mac_ms: 0,
            next_drift_ms: 0,
            next_counters_ms: 0,
        }
    }

    /// `switch` or `switch2`: what the log lines say, and the name of
    /// the section this unit reads.
    fn tag(&self) -> &'static str {
        self.which.key()
    }

    /// Pick up a configuration change. A new host or login means a new
    /// client; turning the section off drops the client and the state.
    fn refresh_config(&mut self) {
        let next = (self.ctx.config)().switch_cfg(self.which).clone();
        let password = (self.ctx.password)(self.which);
        let changed = next != self.cfg;
        if next.desired != self.cfg.desired {
            // What differs from another desired state is news.
            self.drift.clear();
        }
        self.cfg = next;
        let tag = self.tag();
        if !self.cfg.should_poll() {
            if self.reach.link != Link::Off {
                log::info!("{tag}: the section is off; dropping the client");
                self.client = None;
                self.state = SwitchState::default();
                self.forget_bindings();
                self.reached(ReachEvent::Disabled, None);
                self.publish_obs(None);
            }
            return;
        }
        let host = self.cfg.host.trim().to_string();
        let user = self.cfg.user.trim().to_string();
        let fresh = match self.client.as_ref() {
            Some(c) => !c.matches(&host, &user, &password),
            None => true,
        };
        if fresh {
            log::info!("{tag}: talking to {host} as {user}");
            self.client = Some(SwitchClient::new(&host, &user, &password));
            self.state = SwitchState::default();
            self.last_stats = None;
            self.own_port = None;
            // Another switch's exposure says nothing about this one.
            self.mgmt_exposed = Vec::new();
            // Nor does another switch's cabling: the map is this
            // unit's and starts over (ADR 0006 component 22).
            self.forget_bindings();
            // Another switch is another profile: nothing is known about
            // it until its info.cgi has been read.
            self.profile = None;
            self.layout = Layout::widest();
            self.uplink_warned = None;
            self.reached(ReachEvent::Fresh, None);
            self.next_stats_ms = 0;
            self.next_info_ms = 0;
            self.next_mac_ms = 0;
            self.next_drift_ms = 0;
        } else if changed {
            // A changed desired state is re-checked on the next drift
            // pass rather than applied here: applying is the staged
            // path's job (ADR 0006 component 18).
            self.next_drift_ms = 0;
            // A changed uplink is worth saying again if the switch has
            // not got it either.
            self.uplink_warned = None;
            self.check_uplink();
            // A changed uplink changes which port is exempt from the
            // management VLAN report.
            self.check_mgmt_exposure();
        }
    }

    // -----------------------------------------------------------------
    // Polling
    // -----------------------------------------------------------------

    fn poll(&mut self, page: &mut PageBuf) {
        let now = crate::platform::now_ms();
        if !self.reach.may_try(now) {
            return;
        }
        // info.cgi first on a fresh client: the pairing and firmware
        // checks gate everything else (ADR 0006 components 16 and 22).
        if self.state.info.is_none() || now >= self.next_info_ms {
            self.next_info_ms = now + secs(self.cfg.poll.info_s);
            if !self.step(Page::Info, page, |w, p| w.read_health(p)) {
                return;
            }
        }
        if self.reach.wrong_unit {
            // Nothing beyond info.cgi while this is the wrong switch.
            return;
        }
        if now >= self.next_stats_ms {
            self.next_stats_ms = now + secs(self.cfg.poll.stats_s);
            if !self.step(Page::Stats, page, |w, p| w.read_stats(p)) {
                return;
            }
        }
        if now >= self.next_mac_ms {
            self.next_mac_ms = now + secs(self.cfg.poll.mac_s);
            if !self.step(Page::Macs, page, |w, p| w.read_macs(p)) {
                return;
            }
            // The walk is where the controller's own port comes from,
            // and that is the port the report exempts.
            self.check_mgmt_exposure();
        }
        if now >= self.next_drift_ms {
            self.next_drift_ms = now + secs(self.cfg.poll.drift_s);
            if !self.step(Page::Config, page, |w, p| w.read_config_pages(p)) {
                return;
            }
            self.check_drift(page);
            self.check_mgmt_exposure();
        }
        if now >= self.next_counters_ms {
            self.next_counters_ms = now + secs(self.cfg.poll.counters_s);
            self.publish_counters(now);
        }
        let ready = match self.window {
            Window::Reverting { .. } => !self.reach.wrong_unit,
            _ => self.cfg.manage && self.reach.write_block().is_none(),
        };
        if ready {
            self.window_event(WindowEvent::Tick, page);
        }
        // Not only on the passes that read a page: a power action's
        // window has to be able to close on time (ADR 0006 component
        // 22). Once a second is plenty for a 20 s window and keeps the
        // 200 ms tick free of it.
        if now >= self.next_bind_ms {
            self.next_bind_ms = now + BIND_CHECK_MS;
            self.check_bindings(now);
        }
        self.publish_obs(Some(now));
    }

    /// Run one poll step, counting the failure if it fails. False when
    /// the step failed, so the caller stops this pass.
    fn step(
        &mut self,
        what: Page,
        page: &mut PageBuf,
        step: impl FnOnce(&mut Self, &mut PageBuf) -> Result<(), ClientError>,
    ) -> bool {
        match step(self, page) {
            Ok(()) => {
                self.reached(ReachEvent::Read(what), None);
                true
            }
            // The memory gate said no, so the request never left the
            // board (ADR 0001 component 27). That says nothing about
            // the switch: this pass stops and the next one tries
            // again, and nothing is counted or reported.
            Err(ClientError::Busy(who)) => {
                log::debug!("{}: this pass waits, {who} has the memory gate", self.tag());
                false
            }
            Err(e) => {
                self.note_failure(what, &e);
                false
            }
        }
    }

    fn note_failure(&mut self, page: Page, error: &ClientError) {
        let now = crate::platform::now_ms();
        self.reached(ReachEvent::Failed(page, error.failure()), Some(error));
        log::warn!(
            "{}: poll failed ({error}), {} in a row",
            self.tag(),
            self.reach.fails()
        );
        if self.reach.bad_page == Some(page) {
            let soon = now + BAD_PAGE_RETRY_MS;
            match page {
                Page::Config => self.next_drift_ms = self.next_drift_ms.min(soon),
                Page::Macs => self.next_mac_ms = self.next_mac_ms.min(soon),
                // Read at least this often anyway.
                Page::Info | Page::Stats => {}
            }
        }
        if error.is_unreachable() && !self.reach.is_up() {
            self.try_other_address();
        }
    }

    /// A planned address change can have moved the switch while the
    /// section still names the old `host`, or a reboot can have moved it
    /// back: the next attempt goes to the other of the two.
    fn try_other_address(&mut self) {
        let Some(client) = self.client.as_mut() else {
            return;
        };
        let other =
            reach::other_address(client.host(), &self.cfg.host, self.cfg.desired.ip.as_ref());
        if let Some(other) = other {
            log::info!(
                "{}: no answer on {}, trying {other}",
                self.which.key(),
                client.host()
            );
            client.set_host(&other);
        }
    }

    /// One step of the reachability state, and what it has to announce.
    /// `error` is what the last poll failed with, for the event.
    fn reached(&mut self, event: ReachEvent, error: Option<&ClientError>) {
        let (next, action) = reach::step(self.reach, event, crate::platform::now_ms());
        self.reach = next;
        FAULT_SHADOW[self.which.index()].store(next.fault_bits(), Ordering::Relaxed);
        self.publish_faults();
        if !next.is_up() {
            // The edges a switch that stopped answering did not report
            // are nobody's fault: the open windows go, the map stays
            // (ADR 0006 component 22).
            self.binder.forget_pending();
        }
        match action {
            Some(ReachAction::Reachable) => {
                self.event("switch_reachable", None, None);
                log::info!("{}: answering", self.tag());
            }
            Some(ReachAction::Unreachable) => {
                self.event("switch_unreachable", None, error.map(|e| format!("{e}")));
                self.publish_obs(None);
            }
            None => {}
        }
    }

    /// Put the union of the two switches into the Modbus word (ADR 0006
    /// component 26: raised while either has the condition).
    fn publish_faults(&self) {
        let union = FAULT_SHADOW[0].load(Ordering::Relaxed) | FAULT_SHADOW[1].load(Ordering::Relaxed);
        self.ctx
            .faults
            .fetch_or(union & SWITCH_FAULTS, Ordering::Relaxed);
        self.ctx
            .faults
            .fetch_and(!(SWITCH_FAULTS & !union), Ordering::Relaxed);
    }

    /// Resolve the (model, firmware) pair against the profile table and
    /// take the row's layout (ADR 0006 component 24).
    ///
    /// Writes need a `verified` row. No row at all and a `read_only`
    /// row both keep `switch_fw_unknown` and the `switch_unsupported`
    /// fault bit; the log line says which of the two it is.
    fn resolve_profile(&mut self, model: &str, firmware: &str, wrong_unit: bool) {
        let tag = self.tag();
        let found = profile::lookup(model, firmware);
        let layout: &'static Layout = found.map_or_else(Layout::widest, |p| &p.layout);
        if !core::ptr::eq(layout, self.layout) {
            log::info!("{tag}: reading it as a {} port unit", layout.ports);
            self.uplink_warned = None;
        }
        self.layout = layout;
        self.profile = found;
        if let Some(client) = self.client.as_mut() {
            client.set_layout(layout);
        }

        let verified = found.is_some_and(Profile::may_write);
        let was = self.reach.support;
        self.reached(
            ReachEvent::Identified {
                wrong_unit,
                verified,
            },
            None,
        );
        if self.reach.support == was {
            self.check_uplink();
            return;
        }
        if !verified {
            match found {
                Some(row) => log::warn!(
                    "{tag}: {model} {firmware} is a {} profile in this image; monitoring \
                     continues, writes are refused",
                    row.tier.as_str()
                ),
                None => log::warn!(
                    "{tag}: {model} {firmware} is not a switch this image was tested against; \
                     monitoring continues, writes are refused"
                ),
            }
            self.event(
                "switch_fw_unknown",
                None,
                Some(format!("{model} {firmware}")),
            );
        } else {
            log::info!("{tag}: {model} {firmware} is a verified profile; writes are allowed");
        }
        self.check_uplink();
    }

    /// Say once when the section's `uplink_port` names a port this unit
    /// has not got: it then counts as "no uplink declared" and protects
    /// nothing (ADR 0006 component 24).
    fn check_uplink(&mut self) {
        let Some(port) = self.cfg.uplink() else {
            return;
        };
        if self.layout.is_port(port) {
            self.uplink_warned = None;
            return;
        }
        if self.uplink_warned == Some(port) {
            return;
        }
        self.uplink_warned = Some(port);
        log::warn!(
            "{tag}: {tag}.uplink_port is {port} but this switch has {} port(s), so no uplink \
             is declared and only the controller's own port is protected",
            self.layout.ports,
            tag = self.tag()
        );
    }

    /// `info.cgi`: the pairing check, the firmware check and the
    /// reboot check.
    fn read_health(&mut self, page: &mut PageBuf) -> Result<(), ClientError> {
        let tag = self.tag();
        let Some(client) = self.client.as_mut() else {
            return Ok(());
        };
        let (info, links) = client.read_info(page)?;

        // Pairing (ADR 0006 component 22, the part that is in scope):
        // a switch whose MAC is not the configured one is not ours.
        let want = self.cfg.mac.trim();
        let wrong = !want.is_empty() && !same_mac(&info.mac, want);
        if wrong && !self.reach.wrong_unit {
            log::error!(
                "{tag}: {} answers with MAC {} but {tag}.mac says {want}; talking to nothing \
                 but info.cgi",
                self.cfg.host,
                info.mac
            );
            self.event(
                "switch_mismatch",
                None,
                Some(format!("MAC {} is not {want}", info.mac)),
            );
        }

        // The profile (ADR 0006 component 24): the (model, firmware)
        // pair decides the layout the pages are read with and whether
        // anything may be written at all.
        self.resolve_profile(&info.model, &info.firmware, wrong);

        // An uptime that went down is a reboot, and a reboot drops
        // everything that was applied but not saved.
        if self.last_uptime_s != 0 && info.uptime_s + 5 < self.last_uptime_s {
            log::warn!(
                "{tag}: uptime went from {} s to {} s, so it rebooted",
                self.last_uptime_s,
                info.uptime_s
            );
            self.event(
                "switch_reboot",
                None,
                Some(format!("uptime {} s", info.uptime_s)),
            );
            self.last_stats = None;
            let reverting = matches!(self.window, Window::Reverting { .. });
            self.turn(WindowEvent::Rebooted);
            if reverting {
                self.event("switch_reverted", None, Some(String::from("reboot")));
            }
        }
        self.turn(WindowEvent::Unit(&info.mac));
        self.last_uptime_s = info.uptime_s;
        self.state.info = Some(info);
        // info.cgi carries the link state too, which keeps the port
        // list usable before the first stats read.
        if self.state.stats.is_empty() {
            self.state.stats = links
                .iter()
                .map(|l| PortStats {
                    port: l.port,
                    enabled: true,
                    link: l.link,
                    ..PortStats::default()
                })
                .collect();
        }
        Ok(())
    }

    /// `port.cgi?page=stats`: link state and the counters, plus the
    /// `switch_port` events a change produces.
    fn read_stats(&mut self, page: &mut PageBuf) -> Result<(), ClientError> {
        let tag = self.tag();
        let Some(client) = self.client.as_mut() else {
            return Ok(());
        };
        let stats = client.read_stats(page)?;
        let now = crate::platform::now_ms();

        // A counter that went down with a stable uptime is a Clear on
        // the web UI; with a lower uptime it is the reboot, which
        // read_health has already reported.
        if let Some((previous, _)) = self.last_stats.as_ref()
            && counters::counters_went_backwards(previous, &stats)
        {
            log::info!("{tag}: the counters were reset");
        }

        let mut link_changed = false;
        for port in &stats {
            let was = self.state.stats_port(port.port).copied();
            let changed = was.map(|w| (w.link, w.enabled)) != Some((port.link, port.enabled));
            if was.is_some() && changed {
                link_changed = true;
            }
        }
        let previous = core::mem::replace(&mut self.state.stats, stats);
        if self.last_stats.is_none() {
            self.last_stats = Some((self.state.stats.clone(), now));
        }

        if link_changed {
            // The negotiated speed of a port that just came up only
            // shows on the port page (ADR 0006 component 17).
            if let Some(client) = self.client.as_mut() {
                match client.read_ports(page) {
                    Ok(ports) => self.state.ports = ports,
                    Err(e) => log::warn!("{tag}: the port page did not read back: {e}"),
                }
            }
            for port in self.state.stats.clone() {
                let was = previous.iter().find(|p| p.port == port.port);
                if was.map(|w| (w.link, w.enabled)) == Some((port.link, port.enabled)) {
                    continue;
                }
                let speed = self
                    .state
                    .port(port.port)
                    .map(|p| if port.link { p.speed_actual } else { p.speed })
                    .unwrap_or_default();
                let node = self.cfg.desired.node_of_port(port.port);
                self.event_for(
                    "switch_port",
                    Some(port.port),
                    node,
                    Some(format!(
                        "link {} at {speed}, admin {}",
                        if port.link { "up" } else { "down" },
                        if port.enabled { "enabled" } else { "disabled" }
                    )),
                );
            }
            // A link change moves MACs about, so the table is worth
            // re-reading soon (ADR 0006 component 17).
            self.next_mac_ms = now;
        }
        Ok(())
    }

    /// The MAC table walk, which is also how the controller finds its
    /// own port and therefore what is protected.
    fn read_macs(&mut self, page: &mut PageBuf) -> Result<(), ClientError> {
        let tag = self.tag();
        let Some(client) = self.client.as_mut() else {
            return Ok(());
        };
        self.state.macs = client.walk_macs(MAC_PAGES, page)?;
        let own_mac = self.ctx.own_mac.clone();
        let found = self.state.port_of_mac(&own_mac);
        if found != self.own_port {
            match found {
                Some(port) => log::info!(
                    "{tag}: the controller's own MAC {own_mac} is on port {port}, which is \
                     protected from VLAN and admin-state changes"
                ),
                None => log::info!(
                    "{tag}: the controller's own MAC {own_mac} is not in the switch's table, so \
                     every port is protected until it is"
                ),
            }
            self.own_port = found;
        }
        Ok(())
    }

    /// The configuration pages the desired state needs, read in one go
    /// for the drift check and before a reconcile.
    fn read_config_pages(&mut self, page: &mut PageBuf) -> Result<(), ClientError> {
        let Some(client) = self.client.as_mut() else {
            return Ok(());
        };
        self.state.vlans = Some(client.read_vlans(page)?);
        self.state.port_vlans = client.read_port_vlans(page)?;
        self.state.ports = client.read_ports(page)?;
        self.state.jumbo = Some(client.read_jumbo(page)?);
        self.state.loop_cfg = Some(client.read_loop(page)?);
        self.state.ip = Some(client.read_ip(page)?);
        // Storm control and the rate limits are only read when the
        // desired state mentions them: two more 400 ms pages otherwise
        // buy nothing.
        if self.cfg.desired.storm.is_some() {
            self.state.storm = client.read_storm(page)?;
        }
        Ok(())
    }

    /// Report what differs from the desired state, and put it back when
    /// `enforce` says so.
    fn check_drift(&mut self, page: &mut PageBuf) {
        let tag = self.tag();
        if !self.cfg.manage || self.cfg.desired.is_empty() {
            self.drift.clear();
            return;
        }
        let drift = plan::drift(self.layout, &self.state, &self.cfg.desired);
        if drift == self.drift {
            return;
        }
        self.drift = drift;
        if self.drift.is_empty() {
            return;
        }
        log::warn!("{tag}: drifted from the desired state: {:?}", self.drift);
        self.event("switch_drift", None, Some(self.drift.join("; ")));
        if self.cfg.enforce {
            // The desired state was confirmed once already, so putting
            // it back is applied and saved at once, with no new confirm
            // window (ADR 0006, "Who wins").
            // Not while a change is staged, on its way back, or not
            // saved yet: that would write it to the switch's flash.
            if !self.window.may_enforce() || (self.ctx.unsettled)(self.which) {
                log::warn!("{tag}: enforce waits until the staged change is confirmed or undone");
                return;
            }
            if self.reach.write_block().is_some() {
                return;
            }
            log::warn!("{tag}: enforce is on, putting the desired state back");
            if self.apply_desired(page).is_some() {
                self.window_event(WindowEvent::Enforced, page);
            }
        }
    }

    // -----------------------------------------------------------------
    // The node-to-port map (ADR 0006 component 22)
    // -----------------------------------------------------------------

    /// A node power change the controller made: open its window, if
    /// this switch is being polled at all.
    fn note_action(&mut self, action: Action) {
        if !self.reach.is_up() {
            // No link state to compare with, so the action is no
            // evidence and must not expire into a miss.
            return;
        }
        self.binder.action(action);
    }

    /// Forget the map: another switch at this section, or none.
    fn forget_bindings(&mut self) {
        self.binder.reset();
        self.publish_bound();
    }

    /// Leave the nodes this switch has bound where the other unit can
    /// see them.
    fn publish_bound(&self) {
        if let Ok(mut nodes) = BOUND[self.which.index()].lock() {
            *nodes = self.binder.bound_nodes();
        }
    }

    /// Read the link state and the MAC table against the open power
    /// actions, and report what that proves.
    ///
    /// Report only, like drift and the management VLAN: nothing here
    /// writes to the switch, and the map is never configured.
    fn check_bindings(&mut self, now: u64) {
        let ignore: Vec<u8> = [self.cfg.uplink(), self.own_port]
            .into_iter()
            .flatten()
            .collect();
        let links = bind::links_of(self.layout, &self.state);
        let view = bind::View {
            links: &links,
            macs: &self.state.macs,
            ignore: &ignore,
            desired: &self.cfg.desired,
        };
        let events = self.binder.observe(now, &view);
        self.publish_bound();
        for event in events {
            // A controller with two switches hears every action on
            // both; a node the other switch has bound says nothing
            // about this one (ADR 0006 component 26).
            match &event {
                BindEvent::Unbound { node } if bound_elsewhere(self.which, *node) => continue,
                BindEvent::Mismatch if anything_bound_elsewhere(self.which) => continue,
                _ => {}
            }
            let detail = event.detail();
            let line = detail.clone().unwrap_or_default();
            match &event {
                BindEvent::Bound { .. } | BindEvent::Moved { .. } => {
                    log::info!("{}: {line}", self.tag())
                }
                _ => log::warn!("{}: {line}", self.tag()),
            }
            self.event_for(event.what(), event.port(), event.node(), detail);
        }
    }

    /// Report which ports carry VLAN 1, the switch's management VLAN,
    /// and should not (ADR 0006 component 25).
    ///
    /// Report only, like drift, and whatever `manage` says: nothing is
    /// written, no fault bit is set and the planner knows nothing about
    /// this. The fix is a desired state that makes the node ports
    /// access ports in a data VLAN.
    ///
    /// Called whenever the port VLAN page, the controller's own port or
    /// the uplink can have changed, so at the latest on the drift tick.
    fn check_mgmt_exposure(&mut self) {
        let tag = self.tag();
        let Some(exposed) =
            mgmt::exposed(self.layout, &self.state, self.cfg.uplink(), self.own_port)
        else {
            // No own port yet, or the page was not read: there is no
            // telling which port to exempt, so nothing is reported and
            // the last report stands.
            return;
        };
        if exposed == self.mgmt_exposed {
            return;
        }
        self.mgmt_exposed = exposed;
        if self.mgmt_exposed.is_empty() {
            log::info!("{tag}: only the uplink and the controller's own port carry VLAN 1 again");
            self.event("switch_mgmt_closed", None, None);
            return;
        }
        let list = mgmt::port_list(&self.mgmt_exposed);
        log::warn!(
            "{tag}: port(s) {list} carry VLAN 1, the switch's management VLAN: whatever hangs \
             there can reach the switch's web UI"
        );
        self.event("switch_mgmt_exposed", None, Some(list));
    }

    // -----------------------------------------------------------------
    // Requests
    // -----------------------------------------------------------------

    fn handle(&mut self, verb: SwitchVerb, page: &mut PageBuf) {
        // What happened to the staged section counts even while the
        // switch is not polled: the state machine carries on when it is.
        let window = match verb {
            SwitchVerb::Staged => {
                // The section it is about, not the one of the last tick.
                self.refresh_config();
                Some(WindowEvent::Staged)
            }
            SwitchVerb::Confirmed => Some(WindowEvent::Confirmed),
            SwitchVerb::Revert => Some(WindowEvent::Revert),
            _ => None,
        };
        if let Some(event) = window {
            if self.window.undo().is_none() && event != WindowEvent::Staged {
                log::info!("{}: {verb:?} with nothing applied to the switch", self.tag());
            }
            self.window_event(event, page);
            return;
        }
        if !self.cfg.should_poll() {
            log::warn!(
                "{}: {verb:?} ignored, no switch is configured",
                self.tag()
            );
            return;
        }
        if !self.writes_allowed(page) {
            return;
        }
        match verb {
            SwitchVerb::Port {
                port,
                enabled,
                force,
            } => self.port_command(port, enabled, force, page),
            SwitchVerb::Save => {
                if self.window.may_save() {
                    let saved = self.save_now(page);
                    self.window_event(WindowEvent::Saved(saved), page);
                } else {
                    self.refuse(String::from(
                        "save: the switch runs a change that is not confirmed; confirm or \
                         revert it first",
                    ));
                }
            }
            SwitchVerb::Reboot => {
                if self.reboot_switch(page) {
                    self.window_event(WindowEvent::Rebooted, page);
                }
            }
            SwitchVerb::FactoryReset => {
                if let Some(client) = self.client.as_mut() {
                    match client.factory_reset(page) {
                        Ok(()) => {
                            self.event("switch_factory_reset", None, None);
                            self.window_event(WindowEvent::Rebooted, page);
                        }
                        Err(e) => self.refuse(format!("factory reset: {e}")),
                    }
                }
                self.state = SwitchState::default();
            }
            SwitchVerb::Reconcile => {
                if self.window.may_apply() {
                    self.reconcile(page);
                } else {
                    self.refuse(String::from(
                        "reconcile: an earlier change is still being saved or undone",
                    ));
                }
            }
            // Handled above.
            SwitchVerb::Staged | SwitchVerb::Confirmed | SwitchVerb::Revert => {}
        }
    }

    /// One step of the confirm window.
    fn turn(&mut self, event: WindowEvent<'_>) -> Option<WindowAction> {
        let open = self.window != Window::Clean;
        let state = core::mem::take(&mut self.window);
        let (next, action) = window::step(state, event, crate::platform::now_ms());
        self.window = next;
        if open && self.window == Window::Clean {
            // What drifted while it was open was not looked at with
            // `enforce` in mind.
            self.drift.clear();
            self.next_drift_ms = 0;
        }
        action
    }

    /// One event of the confirm window, and what it asks for.
    fn window_event(&mut self, event: WindowEvent<'_>, page: &mut PageBuf) {
        let mut action = self.turn(event);
        while let Some(todo) = action {
            action = match todo {
                WindowAction::Apply => {
                    if !self.cfg.should_poll() {
                        log::info!("{}: staged, and no switch is configured", self.tag());
                    } else if self.writes_allowed(page) {
                        self.reconcile(page);
                    }
                    None
                }
                WindowAction::Save => {
                    let saved = self.save_confirmed(page);
                    self.turn(WindowEvent::Saved(saved))
                }
                WindowAction::Undo => {
                    let undone = self.take_back(page);
                    self.turn(WindowEvent::Undone(undone))
                }
            };
        }
    }

    /// True when the worker may write. Everything that stops a write is
    /// reported once, as a `switch_refused` event.
    fn writes_allowed(&mut self, page: &mut PageBuf) -> bool {
        if !self.cfg.manage {
            self.refuse(format!(
                "{}.manage is false, so nothing is written to the switch",
                self.tag()
            ));
            return false;
        }
        // A switch that was only just configured: find out what it is
        // before anything is written to it.
        if self.reach.write_block() == Some(WriteBlock::NotRead) {
            self.step(Page::Info, page, |w, p| w.read_health(p));
        }
        let why = match self.reach.write_block() {
            None => return true,
            Some(WriteBlock::Off) => String::from("no switch is configured"),
            Some(WriteBlock::NotRead) => {
                String::from("the switch could not be read, so nothing was applied")
            }
            Some(WriteBlock::WrongUnit) => {
                format!("the switch's MAC is not the one {}.mac names", self.tag())
            }
            Some(WriteBlock::BadPage(_)) => format!(
                "{} {} sent a page this image cannot read, so nothing is written to it",
                self.state.model(),
                self.state.firmware()
            ),
            Some(WriteBlock::ReadOnly) => {
                let what = match self.profile {
                    Some(row) => format!("is a {} profile in this image", row.tier.as_str()),
                    None => String::from("is not a switch this image was tested against"),
                };
                format!(
                    "{} {} {what}, so nothing is written to it",
                    self.state.model(),
                    self.state.firmware()
                )
            }
        };
        self.refuse(why);
        false
    }

    fn refuse(&self, reason: String) {
        log::warn!("{}: refused: {reason}", self.tag());
        (self.ctx.events)(switch_event(
            crate::platform::now_ms(),
            self.which,
            "switch_refused",
            None,
            None,
            Some(reason),
        ));
    }

    /// `switch_port`: enable or disable one port now.
    fn port_command(&mut self, port: u8, enabled: bool, force: bool, page: &mut PageBuf) {
        // The port page has to be current: the form resends the speed,
        // duplex and flow control the port already has.
        if self.step(Page::Config, page, |w, p| w.read_port_page(p)) {
            let protected = self.protected(force);
            match plan::port_enable_op(self.layout, &self.state, port, enabled, &protected) {
                Ok(op) => self.apply_ops(&[op], "switch_port", page),
                Err(e) => self.refuse(e),
            }
        }
    }

    fn read_port_page(&mut self, page: &mut PageBuf) -> Result<(), ClientError> {
        let Some(client) = self.client.as_mut() else {
            return Ok(());
        };
        self.state.ports = client.read_ports(page)?;
        Ok(())
    }

    /// The protected set: the uplink and the controller's own port, or
    /// everything while that port is unknown. `force` clears it.
    fn protected(&self, force: bool) -> Protected {
        if force {
            Protected::none()
        } else {
            // An uplink this unit has not got is dropped here; the log
            // line for it comes from `check_uplink`.
            Protected::new(self.layout, self.cfg.uplink(), self.own_port)
        }
    }

    /// Read, plan, apply; nothing is saved.
    fn reconcile(&mut self, page: &mut PageBuf) {
        let tag = self.tag();
        if self.cfg.desired.is_empty() {
            self.refuse(format!(
                "{tag}.desired is empty, so there is nothing to apply"
            ));
            return;
        }
        if !self.step(Page::Config, page, |w, p| w.read_config_pages(p)) {
            self.refuse(String::from(
                "the switch could not be read, so nothing was applied",
            ));
            return;
        }
        match self.apply_desired(page) {
            Some(applied) => {
                if self.window.undo().is_some() {
                    log::warn!(
                        "{tag}: {applied} op(s) applied and not saved; a confirm saves them, the \
                         deadline undoes them"
                    );
                }
            }
            None => log::info!("{tag}: already in the desired state"),
        }
    }

    /// Plan the desired state and apply it. Returns how many ops were
    /// applied, or `None` when there was nothing to do or nothing could
    /// be done.
    fn apply_desired(&mut self, page: &mut PageBuf) -> Option<usize> {
        let protected = self.protected(false);
        let made = plan::plan(self.layout, &self.state, &self.cfg.desired, &protected);
        for refusal in &made.refusals {
            self.refuse(format!("{}: {}", refusal.kind.as_str(), refusal.reason));
        }
        if !made.unread.is_empty() {
            self.refuse(format!(
                "these pages have not been read: {}",
                made.unread.join(", ")
            ));
            return None;
        }
        if made.ops.is_empty() {
            self.drift.clear();
            return None;
        }
        // Before the first write: while the section is staged, this is
        // where the window learns what a revert goes back to (ADR 0006
        // component 18).
        let write = WindowEvent::Write {
            state: &self.state,
            desired: &self.cfg.desired,
        };
        let window = core::mem::take(&mut self.window);
        self.window = window::step(window, write, crate::platform::now_ms()).0;
        let count = made.ops.len();
        self.apply_ops(&made.ops, "switch_reconciled", page);
        Some(count)
    }

    /// Carry out a list of ops, read back and report.
    fn apply_ops(&mut self, ops: &[Op], what: &str, page: &mut PageBuf) {
        let tag = self.tag();
        let mut done: Vec<String> = Vec::new();
        for op in ops {
            let Some(client) = self.client.as_mut() else {
                return;
            };
            // An address change moves the switch: follow it before the
            // read-back, which is the one op whose verify needs the new
            // address (ADR 0006 component 18). The address is the op's:
            // an undo moves it back, and by then the section may say
            // something else.
            let follow = op.new_address().map(String::from);
            match client.apply(op, page) {
                Ok(()) => done.push(op.detail.clone()),
                Err(e) => {
                    self.refuse(format!("{} failed: {e}", op.detail));
                    break;
                }
            }
            if let Some(host) = follow
                && let Some(client) = self.client.as_mut()
            {
                log::warn!("{tag}: following it to its new address {host}");
                client.set_host(&host);
            }
        }
        if done.is_empty() {
            return;
        }
        self.last_reconcile_ms = crate::platform::now_ms();
        // Read back: what the switch says now is what the next plan and
        // the next drift check work from.
        if self.step(Page::Config, page, |w, p| w.read_config_pages(p)) {
            self.drift = if self.cfg.desired.is_empty() {
                Vec::new()
            } else {
                plan::drift(self.layout, &self.state, &self.cfg.desired)
            };
            if !self.drift.is_empty() {
                log::warn!(
                    "{tag}: after applying, these still differ: {:?}",
                    self.drift
                );
            }
            // A port VLAN op can have opened or closed the management
            // VLAN on a port.
            self.check_mgmt_exposure();
        }
        self.event(what, None, Some(done.join("; ")));
        self.publish_obs(None);
    }

    /// Save what was confirmed (ADR 0006's invariant: nothing else gets
    /// here). False when it is not in the switch's flash.
    fn save_confirmed(&mut self, page: &mut PageBuf) -> bool {
        if !self.reach.is_up() || !self.cfg.manage || self.reach.write_block().is_some() {
            self.refuse(String::from(
                "save: the switch cannot be written to now; the confirmed change is saved when \
                 it can",
            ));
            return false;
        }
        self.save_now(page)
    }

    fn save_now(&mut self, page: &mut PageBuf) -> bool {
        let Some(client) = self.client.as_mut() else {
            return false;
        };
        match client.save(page) {
            Ok(()) => {
                self.event("switch_saved", None, None);
                true
            }
            Err(e) => {
                self.refuse(format!("save: {e}"));
                false
            }
        }
    }

    /// Take the unconfirmed change back: undo while the switch is
    /// reachable, reboot it otherwise, and say which it was (ADR 0006
    /// component 18). False when neither worked; it is tried again.
    fn take_back(&mut self, page: &mut PageBuf) -> bool {
        let tag = self.tag();
        if self.reach.is_up() && self.step(Page::Config, page, |w, p| w.read_config_pages(p)) {
            let Some(undo) = self.window.undo() else {
                return true;
            };
            let back = plan::undo(self.layout, &self.state, &undo.baseline, &undo.touched);
            if !back.ops.is_empty() {
                log::warn!("{tag}: undoing {} op(s)", back.ops.len());
                self.apply_ops(&back.ops, "switch_reverting", page);
            }
            // Did it land? The read-back has to match the baseline.
            let Some(undo) = self.window.undo() else {
                return true;
            };
            let left = plan::undo(self.layout, &self.state, &undo.baseline, &undo.touched);
            if left.ops.is_empty() {
                self.event("switch_reverted", None, Some(String::from("undo")));
                return true;
            }
            log::error!(
                "{tag}: the undo did not verify ({:?}); rebooting the switch instead",
                left.summary()
            );
        }
        // Either the switch is gone or the undo did not verify. A
        // reboot drops everything unsaved, and the flash still holds
        // the last confirmed configuration.
        if !self.reboot_switch(page) {
            log::error!("{tag}: the change may still be on the switch; trying again");
            return false;
        }
        self.event("switch_reverted", None, Some(String::from("reboot")));
        true
    }

    /// Reboot the switch and wait for it to come back.
    /// False when it could not be asked to, or did not come back as one
    /// that rebooted: a request that got no answer looks the same whether
    /// the reboot cut it off or the switch never had it.
    fn reboot_switch(&mut self, page: &mut PageBuf) -> bool {
        let Some(client) = self.client.as_mut() else {
            return false;
        };
        if let Err(e) = client.reboot(page) {
            self.refuse(format!("reboot: {e}"));
            return false;
        }
        self.event("switch_reboot", None, Some(String::from("asked for")));
        // Every port is down for about 3 s; nothing else here may run
        // in the meantime, and the watchdog is fed while we wait.
        let end = crate::platform::now_ms() + client::REBOOT_WAIT.as_millis() as u64;
        while crate::platform::now_ms() < end {
            crate::platform::feed_task_watchdog();
            thread::sleep(TICK);
        }
        self.state = SwitchState::default();
        self.last_stats = None;
        self.next_info_ms = 0;
        self.next_stats_ms = 0;
        self.next_mac_ms = 0;
        self.next_drift_ms = 0;
        // An address this window changed is the old one again.
        if let Some(undo) = self.window.undo()
            && undo.touched.ip.is_some()
            && let Some(was) = undo.baseline.ip.as_ref()
            && let Some(client) = self.client.as_mut()
        {
            client.set_host(&was.ip);
        }
        // Kept when it does not answer, so that the poll sees the reboot
        // once it does.
        let uptime_s = core::mem::take(&mut self.last_uptime_s);
        let read = self.step(Page::Info, page, |w, p| w.read_health(p));
        let rebooted = read && self.last_uptime_s < REBOOTED_WITHIN_S;
        if !rebooted {
            self.last_uptime_s = uptime_s;
            log::error!("{}: it did not come back from a reboot", self.tag());
        }
        rebooted
    }

    // -----------------------------------------------------------------
    // Publishing
    // -----------------------------------------------------------------

    fn event(&self, what: &str, port: Option<u8>, detail: Option<String>) {
        self.event_for(what, port, None, detail);
    }

    fn event_for(
        &self,
        what: &str,
        port: Option<u8>,
        node: Option<u8>,
        detail: Option<String>,
    ) {
        (self.ctx.events)(switch_event(
            crate::platform::now_ms(),
            self.which,
            what,
            port,
            node,
            detail,
        ));
    }

    /// Write the summary into this switch's slot of the shared
    /// snapshot (ADR 0006 component 26: `switch` and `switch2`).
    fn publish_obs(&self, _now: Option<u64>) {
        let Ok(mut observed) = self.ctx.observed.write() else {
            return;
        };
        let slot = observed.switch_slot(self.which);
        if !self.cfg.should_poll() {
            *slot = None;
            return;
        }
        let mut obs = if self.reach.is_up() {
            SwitchObs::of_state(self.layout, &self.state, &self.cfg.desired)
        } else {
            SwitchObs::unreachable(slot.as_ref())
        };
        obs.drift = self.drift.clone();
        obs.mgmt_exposed = self.mgmt_exposed.clone();
        // What the controller's own power actions proved about the
        // cabling (ADR 0006 component 22). Published while the switch
        // is away too: the map is the controller's, not the switch's.
        self.binder.apply(&mut obs);
        obs.last_reconcile = self.last_reconcile_ms;
        obs.mismatch = self.reach.wrong_unit;
        obs.fw_unknown = self.reach.fw_unknown();
        obs.managed = self.cfg.manage;
        *slot = Some(obs);
    }

    /// Build the counters payload and leave it for the MQTT worker.
    fn publish_counters(&mut self, now: u64) {
        if self.state.stats.is_empty() {
            return;
        }
        let previous = self
            .last_stats
            .as_ref()
            .map(|(stats, ms)| (stats.as_slice(), *ms));
        let rates = counters::rates(previous, &self.state.stats, now);
        self.last_stats = Some((self.state.stats.clone(), now));
        match rates.to_json() {
            Ok(json) => {
                if let Ok(mut slot) = COUNTERS[self.which.index()].lock() {
                    *slot = Some(json);
                }
            }
            Err(e) => log::warn!(
                "{}: the counters payload did not serialise: {e}",
                self.tag()
            ),
        }
    }
}

/// Seconds as milliseconds, with a floor so a zero cannot busy-loop.
fn secs(s: u32) -> u64 {
    u64::from(s.max(1)) * 1000
}
