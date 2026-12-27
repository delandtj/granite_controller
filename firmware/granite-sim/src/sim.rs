//! The simulated controller: the real core over the fake board, plus the
//! side-effect handling the firmware's main loop does (persisting a
//! confirmed section, reverting an unconfirmed one, factory reset,
//! reboot, probe scan).

use std::time::Instant;

use granite_core::api::{ApiCtx, ApiRequest, ApiResponse, AuthState, Dispatcher};
use granite_core::boot::BootPolicyWatch;
use granite_core::config::{Config, Secrets, Section};
use granite_core::confirm::{ConfirmAction, ConfirmEvent, Stage};
use granite_core::dispatch::{DispatchCtx, SideEffect, dispatch_as};
use granite_core::jobs::JobLog;
use granite_core::msg::{
    Command, CommandKind, EventKind, Origin, Reply, event_from_client, event_from_rule,
};
use granite_core::node::BootPolicy;
use granite_core::observed::{Observed, ProbeObs};
use granite_core::plane::{ClientEvent, PlaneClient, UpdatePolicy};
use granite_core::rules::RuleEngine;
use granite_core::{NodeId, Target};

use crate::fakes::FakeSensors;
use crate::planes::FakePlaneLink;
use crate::platform::{SimIdentity, SimNet, SimOta, SimPlatform, SimRng, SimStore};
use crate::scenario::Scenario;

/// How often the simulator ticks.
///
/// The firmware polls the plane client every 50-100 ms and the rules
/// once a second; 20 Hz on the host is the same cadence, and it matches
/// the planes' own 20 Hz cycle.
pub const TICK_MS: u64 = 50;

/// How long a plane boot waits before its nodes' policies are applied
/// \[ms\]: long enough for that plane's slot reports. granite-core
/// decides when a boot policy runs ([`granite_core::boot`]).
pub const BOOT_POLICY_AFTER_MS: u64 = granite_core::boot::BOOT_POLICY_SETTLE_MS;

/// The part of the simulator the core owns: the plane client over the
/// fake plane link, the job log, the rule engine and the snapshot they
/// work from. [`Dispatcher`] is implemented here, which is how the HTTP
/// API reaches [`granite_core::dispatch::dispatch`].
pub struct SimCore {
    /// Device id, needed by `factory_reset`.
    pub device_id: String,
    /// The controller's side of the plane link (ADR 0004 decision 5).
    pub plane: PlaneClient,
    /// The plane link and the planes on it. A plane is a separate MCU:
    /// it runs whether or not the controller asks it anything.
    pub planes: FakePlaneLink,
    /// The jobs a command became, waiting for the plane's result.
    pub jobs: JobLog,
    /// The fake sensors of the controller board.
    pub sensors: FakeSensors,
    /// The rule engine.
    pub rules: RuleEngine,
    /// The working snapshot.
    pub observed: Observed,
    /// A copy of the live configuration, synced before every request.
    pub config: Config,
    /// The sections waiting for a confirmation, copied from
    /// [`SimNet`](crate::platform::SimNet) on every tick: what lets
    /// `config_confirm` and `config_revert` answer (ADR 0001
    /// component 6).
    pub staged: Vec<Section>,
    /// Side effects the dispatcher asked for.
    pub effects: Vec<SideEffect>,
    /// Events, drained by the tick loop into the MQTT stream.
    pub events: Vec<EventKind>,
    /// Lines read out of the planes' own log rings (ADR 0004, "Plane log
    /// readout"), as level name, target (`planeN`) and message. Drained
    /// by the tick loop into the simulator's log, the way the firmware
    /// puts them in its log ring.
    pub logs: Vec<(&'static str, String, String)>,
    /// Acks of finished jobs, newest last: the simulator's `.../ack/`
    /// topic.
    pub acks: Vec<Reply>,
    /// Monotonic now.
    pub now_ms: u64,
    /// Which planes have booted, so the policies run on a plane boot
    /// and never on the controller's own start.
    boot: BootPolicyWatch,
    /// The last state of each node, so a change can be published.
    last_states: Vec<(NodeId, String, String)>,
}

impl SimCore {
    /// Build the core from a scenario.
    pub fn new(scenario: &Scenario, config: &Config) -> Self {
        let mut core = SimCore {
            device_id: scenario.device_id.clone(),
            // A fixed seed: the sequence numbers have to be
            // reproducible for the tests, and the firmware is the one
            // that passes something from its RNG.
            plane: PlaneClient::new(0x5EED_1234),
            planes: FakePlaneLink::from_scenario(scenario),
            jobs: JobLog::new(),
            sensors: FakeSensors::new(scenario),
            rules: RuleEngine::with_rules(config.rules.rules.clone()),
            observed: Observed::new(),
            config: config.clone(),
            staged: Vec::new(),
            effects: Vec::new(),
            events: Vec::new(),
            logs: Vec::new(),
            acks: Vec::new(),
            now_ms: 0,
            boot: BootPolicyWatch::new(),
            last_states: Vec::new(),
        };
        core.plane.set_policy(config.nodes.plane_update);
        core.plane.set_host_detect_dw(config.nodes.host_detect_dw());
        core.plane
            .set_host_running_dw(config.nodes.host_running_dw());
        core.plane
            .set_no_front_panel(config.nodes.no_front_panel_mask());
        core.refresh_probes();
        core
    }

    /// Re-read the configured probe names onto the ROM ids on the bus.
    fn refresh_probes(&mut self) {
        let roms = self.sensors.scan();
        let mut probes = Vec::new();
        for rom in roms {
            let name = self
                .config
                .nodes
                .probes
                .iter()
                .find(|p| granite_core::hal::rom_id_from_hex(&p.rom) == Some(rom))
                .map(|p| p.name.clone())
                .unwrap_or_default();
            probes.push(ProbeObs {
                rom,
                name,
                centi_c: None,
                ts_ms: 0,
            });
        }
        self.observed.probes = probes;
    }

    /// One pass: the planes, the plane client, the sensors, the
    /// snapshot, the boot policies and the rules.
    pub fn tick(&mut self, now_ms: u64) {
        self.now_ms = now_ms;

        // 1. The planes move first: they are their own MCUs and run on
        //    their own clock.
        self.planes.tick(now_ms);

        // 2. The plane client does whatever is due: discovery, the poll
        //    schedule, EXP_INT, the commands in flight, the config push
        //    and an update (ADR 0004 decision 5).
        self.plane.poll(now_ms, &mut self.planes);

        // 3. The plane's events and the jobs it finished.
        for event in self.plane.drain_events() {
            // A line out of a plane's own log ring is a log line, not an
            // event (ADR 0004, "Plane log readout").
            if let ClientEvent::PlaneLog {
                address,
                level,
                text,
                uptime_ms,
            } = &event
            {
                use granite_core::plane::log as plane_log;
                self.logs.push((
                    plane_log::level_name(*level),
                    plane_log::log_target(*address),
                    plane_log::log_message(text, *uptime_ms),
                ));
                continue;
            }
            if let Some(published) = event_from_client(&event, now_ms) {
                self.events.push(published.kind);
            }
        }
        self.jobs
            .adopt_reapplied(&self.plane.take_reapplied(), now_ms);
        for finished in self.plane.drain_jobs() {
            // A command that fanned out over `all` is acked once, when
            // the last of its jobs has reported.
            let done = self.jobs.finish(&finished, now_ms);
            if let Some(rule) = done.failed_rule {
                self.rules.acted(rule, false, now_ms);
            }
            if let Some(event) = done.event {
                self.events.push(event);
            }
            if let Some(reply) = done.reply {
                self.acks.push(reply);
            }
        }

        // 4. The snapshot every reader works from.
        self.observed.refresh_planes(&self.plane);
        self.jobs.apply(&mut self.observed);
        self.read_sensors(now_ms);
        self.note_state_changes();

        // 5. Boot policies: on a plane boot, never on this start, and
        //    never on a node the operator commanded rail-off (ADR 0004,
        //    "What an Expert Would Ask" and "Boot policy and the
        //    intended-OFF set").
        let run = self.boot.due(
            now_ms,
            &self.observed,
            &self.config.nodes,
            self.plane.intended_off(),
        );
        for (node, policy) in &run.skipped {
            self.logs.push((
                "warn",
                String::from("boot"),
                format!("boot policy {policy} skipped, node {node} intended off"),
            ));
        }
        if !run.apply.is_empty() {
            self.apply_boot_policies(&run.apply);
        }

        // 6. Rules, once a second.
        if now_ms.is_multiple_of(1_000) {
            let fired = self.rules.tick(now_ms, &self.observed);
            for f in fired {
                if !f.retry {
                    self.events.push(event_from_rule(&f, now_ms).kind);
                }
                if let Some(cmd) = f.command() {
                    let reply = self.dispatch_as(&cmd, Origin::Rule);
                    self.rules.acted(f.rule_id, reply.ok, now_ms);
                    // Said once, however often it is asked again.
                    if !reply.ok && !f.retry {
                        // The typed end is the submit's own: the text
                        // is the refusal's sentence, so the event says
                        // `refused` with its code rather than a
                        // `failed` no renderer could have written
                        // (ADR 0009 components 2 and 7).
                        self.events.push(EventKind::ActionFailed {
                            id: cmd.id.clone(),
                            node: f.target.node(),
                            action: cmd.action,
                            error: reply.error.unwrap_or_default(),
                            outcome: reply.outcome,
                            code: reply.code,
                            latch: reply.latch,
                            hard_cut: false,
                            rail_cut: false,
                        });
                    }
                }
            }
        }
    }

    /// Read the controller's own sensors into the snapshot.
    fn read_sensors(&mut self, now_ms: u64) {
        let probes: Vec<(u64, usize)> = self
            .observed
            .probes
            .iter()
            .enumerate()
            .map(|(i, p)| (p.rom, i))
            .collect();
        for (rom, i) in probes {
            let centi = self.sensors.probe_centi_c(rom, now_ms);
            self.observed.probes[i].centi_c = centi;
            self.observed.probes[i].ts_ms = now_ms;
        }
        self.observed.board_temp =
            granite_core::observed::Stamped::new(Some(self.sensors.board_centi_c()), now_ms);
        self.observed.vin_mv =
            granite_core::observed::Stamped::new(Some(self.sensors.vin_mv(now_ms)), now_ms);
        self.observed.dry_in =
            granite_core::observed::Stamped::new(Some(self.sensors.dry_bits()), now_ms);
        self.observed.link_up =
            granite_core::observed::Stamped::new(self.sensors.link_up(), now_ms);
        self.observed.uptime_s =
            granite_core::observed::Stamped::new((now_ms / 1000) as u32, now_ms);
    }

    /// Publish a `node_state` event for every node whose axes moved.
    fn note_state_changes(&mut self) {
        let now: Vec<(NodeId, String, String)> = self
            .observed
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
        for (node, power, host) in &now {
            let before = self.last_states.iter().find(|(id, ..)| id == node);
            let changed = match before {
                None => true,
                Some((_, p, h)) => p != power || h != host,
            };
            if changed {
                self.events.push(EventKind::NodeState {
                    node: *node,
                    power: power.clone(),
                    host: host.clone(),
                });
            }
        }
        self.last_states = now;
    }

    /// The boot policies of ADR 0004 decision 2 for the nodes of a
    /// plane that has just booted.
    fn apply_boot_policies(&mut self, policies: &[(NodeId, BootPolicy)]) {
        for (node, policy) in policies.iter().copied() {
            let action = match policy {
                BootPolicy::Leave => continue,
                BootPolicy::On => CommandKind::On,
                BootPolicy::Off => CommandKind::Off,
            };
            let cmd = Command::new(format!("boot-{node}"), action).with_target(Target::Node(node));
            let reply = self.dispatch_as(&cmd, Origin::BootPolicy);
            if !reply.ok {
                self.events.push(EventKind::ActionFailed {
                    id: cmd.id.clone(),
                    node: Some(node),
                    action,
                    error: reply.error.unwrap_or_default(),
                    outcome: reply.outcome,
                    code: reply.code,
                    latch: reply.latch,
                    hard_cut: false,
                    rail_cut: false,
                });
            }
        }
    }

    /// Apply a configuration change to the parts of the core that cache
    /// it (the update policy, the host-detect threshold, the nodes with
    /// no front panel, the probe names, the rules). The per-node
    /// settings are read when a command is dispatched, so nothing else
    /// has to be pushed for them.
    pub fn reconfigure(&mut self, config: &Config) {
        self.config = config.clone();
        self.plane.set_policy(config.nodes.plane_update);
        self.plane.set_host_detect_dw(config.nodes.host_detect_dw());
        self.plane
            .set_host_running_dw(config.nodes.host_running_dw());
        self.plane
            .set_no_front_panel(config.nodes.no_front_panel_mask());
        self.rules.set_rules(config.rules.rules.clone());
        self.refresh_probes();
    }

    /// The update policy the client is running under.
    pub fn update_policy(&self) -> UpdatePolicy {
        self.plane.policy()
    }
}

impl SimCore {
    /// Dispatch one command, whoever asked for it.
    fn dispatch_as(&mut self, cmd: &Command, origin: Origin) -> Reply {
        let mut ctx = DispatchCtx {
            now_ms: self.now_ms,
            device_id: &self.device_id,
            observed: &self.observed,
            plane: &mut self.plane,
            jobs: &mut self.jobs,
            rules: &mut self.rules,
            config: &mut self.config,
            staged: &self.staged,
            verify_sig: None,
        };
        let mut out = dispatch_as(cmd, &mut ctx, origin);
        // `plane_log` is answered from a read taken for the command:
        // the dispatcher has no link, this does (ADR 0004, "As built").
        let mut log_read: Option<(u8, u8)> = None;
        out.effects.retain(|effect| {
            if let SideEffect::ReadPlaneLog { address, plane } = effect {
                log_read = Some((*address, *plane));
                false
            } else {
                true
            }
        });
        if let Some((address, plane)) = log_read {
            let fresh = self
                .plane
                .read_plane_log_now(address, self.now_ms, &mut self.planes);
            if let Ok(data) =
                granite_core::dispatch::plane_log_data(plane, self.plane.plane_log(address), !fresh)
            {
                out.reply = out.reply.with_data(data);
            }
        }
        if let Some(job) = out.job() {
            self.events.push(EventKind::Accepted {
                id: cmd.id.clone(),
                action: cmd.action,
                target: cmd.target,
                job,
                outcome: granite_core::msg::Outcome::Accepted,
            });
        }
        self.effects.extend(out.effects);
        out.reply
    }
}

impl Dispatcher for SimCore {
    fn dispatch(&mut self, cmd: &Command) -> Reply {
        self.dispatch_as(cmd, Origin::Client)
    }

    /// `?wait=1`: keep ticking until the plane reports this command's
    /// job, or until `timeout_ms` of wall clock has passed.
    ///
    /// The simulator's HTTP handler holds the whole `Sim` while it runs,
    /// so nothing else can advance the clock: this loop does it itself,
    /// sleeping a tick at a time so the fake board moves in real time
    /// the way it does for any other request.
    fn wait_for(&mut self, cmd: &Command, timeout_ms: u32) -> Option<Reply> {
        let deadline = Instant::now() + std::time::Duration::from_millis(u64::from(timeout_ms));
        loop {
            if let Some(reply) = self.finished_reply(&cmd.id) {
                return Some(reply);
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(TICK_MS));
            let now = self.now_ms + TICK_MS;
            self.tick(now);
        }
    }
}

impl SimCore {
    /// The final ack for `id`, if the plane has reported its job.
    /// Scans and does not consume: the ack list is the simulator's
    /// `.../ack/` topic and still has to be published.
    pub fn finished_reply(&self, id: &str) -> Option<Reply> {
        self.acks.iter().rev().find(|r| r.id == id).cloned()
    }
}

/// This run's boot id: the scenario's when it fixes one, a fresh
/// random one otherwise, which is what the board does
/// (ADR 0009 component 4).
fn boot_id(scenario: &Scenario) -> String {
    let fixed = scenario.boot.trim();
    if fixed.is_empty() {
        return granite_core::api::new_boot_id(&mut SimRng);
    }
    fixed.to_ascii_lowercase()
}

/// The whole simulator. Every field is borrowed mutably and separately
/// when an `ApiCtx` is built, which is why they are not one struct.
pub struct Sim {
    /// Wall-clock start, for the monotonic clock.
    pub started: Instant,
    /// Monotonic now in milliseconds.
    pub now_ms: u64,
    /// The live configuration.
    pub config: Config,
    /// The published snapshot the API reads.
    pub observed: Observed,
    /// Sessions, lockout, recovery nonce.
    pub auth: AuthState,
    /// In-memory NVS.
    pub store: SimStore,
    /// System state and the log ring.
    pub platform: SimPlatform,
    /// Identity and recovery.
    pub identity: SimIdentity,
    /// Commit-confirm.
    pub net: SimNet,
    /// Firmware upload target.
    pub ota: SimOta,
    /// Randomness.
    pub rng: SimRng,
    /// The core over the fake board and the planes.
    pub core: SimCore,
    /// The scenario, kept for a reset.
    scenario: Scenario,
    /// Set when the dispatcher asked for a reboot.
    pub reboot_requested: bool,
    /// Block-switch verbs the dispatcher handed to the switch worker
    /// (ADR 0006 component 21). The simulator has no switch to talk to,
    /// so they are recorded here instead of carried out.
    pub switch_requests: Vec<granite_core::dispatch::SwitchRequest>,
}

impl Sim {
    /// Build a simulator for a scenario, serving `cert_pem`.
    pub fn new(scenario: Scenario, cert_pem: &str, key_pem: &str) -> Self {
        let config = Config::default();
        let mut sim = Sim {
            started: Instant::now(),
            now_ms: 0,
            observed: Observed::new(),
            auth: AuthState::with_boot_id(boot_id(&scenario)),
            store: SimStore::default(),
            platform: SimPlatform::new(&scenario),
            identity: SimIdentity::new(&scenario, cert_pem, key_pem),
            net: SimNet::default(),
            ota: SimOta::default(),
            rng: SimRng,
            core: SimCore::new(&scenario, &config),
            config,
            scenario,
            reboot_requested: false,
            switch_requests: Vec::new(),
        };
        sim.platform.log_line(
            "info",
            format!(
                "simulator up: device {} mac {}",
                sim.identity.device_id, sim.identity.mac
            ),
        );
        sim.platform.log_line(
            "warn",
            "no admin password set; the API only accepts /id, /recover and the password route",
        );
        // A scenario's `[crash]` stands in for what the board reads out
        // of RTC memory and the coredump partition at boot (ADR 0007):
        // the record is already there, and the boot says so the way the
        // firmware does.
        if let Some(last) = sim.platform.crash.last.clone() {
            sim.platform
                .log_line("error", format!("crash record: {}", last.summary()));
            sim.platform.push_event(EventKind::Sys {
                what: String::from(last.event_what()),
                detail: Some(last.summary()),
            });
        }
        sim.tick();
        sim
    }

    /// Advance the simulation to the current wall clock.
    pub fn tick(&mut self) {
        self.now_ms = self.started.elapsed().as_millis() as u64;
        self.platform.now_ms = self.now_ms;
        self.net.now_ms = self.now_ms;
        // What the commit-confirm view holds, so a `config_confirm`
        // dispatched during this tick sees it.
        self.core.staged = self.net.book.staged();
        // The core ticks the planes itself: they run on their own clock
        // and the controller sees whatever they have got to by now.
        self.core.tick(self.now_ms);
        self.observed = self.core.observed.clone();
        self.drain_events();
        self.apply_effects();
        self.resolve_staged();
    }

    fn drain_events(&mut self) {
        let events: Vec<EventKind> = std::mem::take(&mut self.core.events);
        for kind in events {
            self.platform.push_event(kind);
        }
        // The planes' own log lines go to the log, not to the event
        // stream: on a board the same lines land in the log ring and on
        // the `.../log` topic.
        let logs = std::mem::take(&mut self.core.logs);
        for (level, target, message) in logs {
            self.platform.log_line(level, format!("{target}: {message}"));
        }
    }

    /// Carry out what the dispatcher asked for, the way the firmware's
    /// main loop does.
    fn apply_effects(&mut self) {
        let effects: Vec<SideEffect> = std::mem::take(&mut self.core.effects);
        for effect in effects {
            match effect {
                SideEffect::ProbeScan => {
                    self.core.reconfigure(&self.config.clone());
                    self.platform.log_line("info", "1-wire bus rescanned");
                }
                SideEffect::SaveSection(section) => {
                    self.save_section(section);
                }
                SideEffect::StageSection(section) => {
                    if let Ok(json) = self.config.section_json(section) {
                        let _ = granite_core::api::NetControl::stage_and_apply(
                            &mut self.net,
                            section,
                            &json,
                        );
                    }
                }
                SideEffect::Ota { url, sha256 } => {
                    self.platform.log_line(
                        "warn",
                        format!("pull OTA is not simulated (url {url}, sha256 {sha256})"),
                    );
                }
                SideEffect::Reboot => {
                    self.reboot_requested = true;
                    self.platform
                        .log_line("warn", "reboot requested; the simulator restarts its state");
                    self.reboot();
                }
                SideEffect::FactoryReset => {
                    self.platform.log_line("warn", "factory reset");
                    self.factory_reset();
                }
                // The commit-confirm cycle over the command channel
                // (ADR 0001 component 6), through the same `NetControl`
                // the HTTP routes use, so `resolve_staged` finishes it
                // exactly as it does for the setup page.
                SideEffect::ConfirmStaged => {
                    if granite_core::api::NetControl::confirm(&mut self.net) == Ok(true) {
                        self.platform
                            .log_line("info", "configuration confirmed over the command channel");
                    }
                }
                SideEffect::RevertStaged => {
                    if granite_core::api::NetControl::revert(&mut self.net) {
                        self.platform
                            .log_line("warn", "configuration reverted over the command channel");
                    }
                }
                SideEffect::Switch(request) => {
                    // The switch worker is a firmware thread with a
                    // socket (ADR 0006 components 16 and 17), so there
                    // is nothing here to carry the verb out: it is
                    // recorded, and a fake switch serving the captured
                    // pages would plug in at this point.
                    self.platform.log_line(
                        "warn",
                        format!("block switch: {request:?} is not simulated"),
                    );
                    self.switch_requests.push(request);
                }
                // Done on the command path, before the ack went out
                // ([`SimCore::dispatch`]), so there is nothing left to
                // do here. A dispatch that is not the simulator's own
                // (there is none) would leave the ack's cached lines
                // marked stale.
                SideEffect::ReadPlaneLog { .. } => {}
            }
        }
        if self.platform.rollback_requested {
            self.platform.rollback_requested = false;
            self.platform
                .log_line("warn", "rollback to the previous slot");
            self.reboot();
        }
    }

    /// The deadline, and what the commit-confirm machine asks for: what
    /// the firmware spreads over the confirm, the config-watch thread and
    /// a restart.
    fn resolve_staged(&mut self) {
        self.net.feed(ConfirmEvent::Tick);
        let actions = std::mem::take(&mut self.net.actions);
        if actions.is_empty() {
            return;
        }
        for action in actions {
            match action {
                ConfirmAction::Promote {
                    section,
                    generation,
                } => {
                    let json = self.net.slots.remove(&section);
                    let ok = json.is_some_and(|json| {
                        granite_core::api::Store::save_section(&mut self.store, section, &json)
                            .is_ok()
                    });
                    self.net.feed(ConfirmEvent::Stored {
                        section,
                        generation,
                        ok,
                    });
                    self.platform
                        .log_line("info", format!("{section} confirmed and stored"));
                }
                ConfirmAction::Undo { section, why } => {
                    self.net.slots.remove(&section);
                    self.platform
                        .log_line("warn", format!("{section} {}", why.as_str()));
                }
                ConfirmAction::Restore { section, why } => {
                    self.restore(section);
                    self.platform.push_event(EventKind::Config {
                        section: Some(section),
                        change: String::from("reverted"),
                        detail: Some(String::from(why.as_str())),
                    });
                }
                // The board restarts into the stored configuration; here
                // only the section goes back, and the page stays up.
                ConfirmAction::Reboot => self.restore(Section::Net),
            }
        }
        self.core.reconfigure(&self.config.clone());
    }

    /// The stored value of `section`, or its defaults, live again.
    fn restore(&mut self, section: Section) {
        if !matches!(self.net.book.stage(section), Some(Stage::Restoring { .. })) {
            return;
        }
        let stored = self
            .store
            .sections
            .get(&section)
            .map_or("{}", String::as_str);
        if let Err(e) = self.config.set_section_json(section, stored) {
            self.platform
                .log_line("error", format!("{section} could not be restored: {e}"));
        }
        self.config.normalise();
        self.net.feed(ConfirmEvent::Restored { section });
    }

    fn save_section(&mut self, section: Section) {
        if let Ok(json) = self.config.section_json(section) {
            let _ = granite_core::api::Store::save_section(&mut self.store, section, &json);
        }
    }

    /// Restart: the configuration survives, node power is untouched.
    ///
    /// The planes are not rebuilt either. ADR 0004 ("the controller
    /// reboots, does any node change state?") answers no: the planes
    /// hold their own state and sequences, and the controller
    /// rediscovers them.
    fn reboot(&mut self) {
        let config = self.config.clone();
        // A restart is a new boot id, so an id from before it matches
        // nothing afterwards (ADR 0009 component 4). A scenario that
        // fixes `boot` keeps its value, which is what makes a payload
        // comparable across runs.
        self.auth = AuthState::with_boot_id(boot_id(&self.scenario));
        // The planes are not rebuilt: ADR 0004 ("the controller
        // reboots, does any node change state?") answers no. They keep
        // running, the fresh client rediscovers them, and whatever a
        // node was doing it keeps doing.
        let planes = std::mem::replace(&mut self.core.planes, FakePlaneLink::new());
        self.core = SimCore::new(&self.scenario, &config);
        self.core.planes = planes;
        self.net.clear();
        self.platform.ota.pending_verify = false;
    }

    /// Erase everything but the factory namespace.
    fn factory_reset(&mut self) {
        self.config = Config::default();
        self.store.sections.clear();
        self.store.secrets = Secrets::default();
        self.auth.close_all();
        self.net.clear();
        // The factory namespace survives: recovery token, fleet key,
        // device certificate.
        self.identity.token_shown = false;
        self.core.reconfigure(&self.config.clone());
        self.platform.push_event(EventKind::Config {
            section: None,
            change: String::from("factory_reset"),
            detail: None,
        });
    }

    /// The plane link and the planes on it.
    pub fn planes(&self) -> &FakePlaneLink {
        &self.core.planes
    }

    /// The plane link, mutably: what a scenario fault injection uses.
    pub fn planes_mut(&mut self) -> &mut FakePlaneLink {
        &mut self.core.planes
    }

    /// Is this credential good? The transport needs to know before it
    /// streams a firmware image into the sink.
    pub fn is_authenticated(&mut self, req: &ApiRequest) -> bool {
        let mut ctx = ApiCtx {
            now_ms: self.now_ms,
            config: &mut self.config,
            observed: &self.observed,
            auth: &mut self.auth,
            store: &mut self.store,
            platform: &mut self.platform,
            identity: &mut self.identity,
            net: &mut self.net,
            ota: &mut self.ota,
            rng: &mut self.rng,
            commands: &mut self.core,
        };
        ctx.password_set() && ctx.is_authenticated(req)
    }

    /// Push an image into the OTA sink in chunks, as the ESP-IDF handler
    /// does, and report what happened.
    pub fn stream_to_ota(&mut self, image: &[u8]) -> granite_core::api::UploadOutcome {
        use granite_core::api::OtaSink as _;
        let mut outcome = granite_core::api::UploadOutcome {
            bytes: image.len() as u64,
            error: None,
        };
        if let Err(e) = self.ota.begin(Some(image.len() as u64)) {
            outcome.error = Some(e);
            return outcome;
        }
        for chunk in image.chunks(4096) {
            if let Err(e) = self.ota.write(chunk) {
                outcome.error = Some(e);
                return outcome;
            }
        }
        outcome
    }

    /// Route one request through [`granite_core::api::handle`].
    pub fn handle(&mut self, req: ApiRequest) -> ApiResponse {
        self.tick();
        self.core.config = self.config.clone();
        let response = {
            let mut ctx = ApiCtx {
                now_ms: self.now_ms,
                config: &mut self.config,
                observed: &self.observed,
                auth: &mut self.auth,
                store: &mut self.store,
                platform: &mut self.platform,
                identity: &mut self.identity,
                net: &mut self.net,
                ota: &mut self.ota,
                rng: &mut self.rng,
                commands: &mut self.core,
            };
            granite_core::api::handle(req, &mut ctx)
        };
        if let Some(done) = self.ota.finished.take() {
            if let Some(slot) = self
                .platform
                .ota
                .slots
                .iter_mut()
                .find(|s| s.label == done.slot)
            {
                slot.state = granite_core::image::SlotState::New;
                slot.version = String::from("uploaded");
            }
            self.platform.log_line(
                "info",
                format!("{} bytes written to {}", done.bytes, done.slot),
            );
        }
        self.core.reconfigure(&self.config.clone());
        self.apply_effects();
        self.resolve_staged();
        self.drain_events();
        response
    }
}
