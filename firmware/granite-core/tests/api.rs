//! The HTTP route table: route matching, the auth gate per route, the
//! first-boot password rule, the login lockout, commit-confirm on a net
//! section, and the JSON shapes clients depend on.

use std::collections::BTreeMap;

use granite_core::api::{
    self, Access, ApiCtx, ApiRequest, Auth, AuthState, Body, Dispatcher, Identity, Method,
    MqttStatus, NetControl, NetStatus, OtaFinish, OtaSink, OtaStatus, Platform, Rng, Route,
    SlotInfo, StagedInfo, Store, StreamKind,
};
use granite_core::config::{Config, Secrets, Section};
use granite_core::dispatch::{DispatchCtx, SideEffect, dispatch};
use granite_core::image::SlotState;
use granite_core::hal::BootReason;
use granite_core::jobs::JobLog;
use granite_core::msg::{Command, CommandKind, EventKind, Reply};
use granite_core::observed::{NodeObs, Observed, PlaneObs, UnitObs};
use granite_core::plane::model::{HostState, PowerState};
use granite_core::plane::{Plane, PlaneClient};
use granite_core::rules::RuleEngine;

const DEVICE: &str = "granite-a1b2c3";

/// This run's boot id, fixed here so a command id is comparable
/// (ADR 0009 component 4).
const BOOT: &str = "7f3a91c2";

// ---------------------------------------------------------------------
// Fakes
// ---------------------------------------------------------------------

#[derive(Default)]
struct FakeStore {
    secrets: Secrets,
    sections: BTreeMap<Section, String>,
    saves: Vec<Section>,
    fail: bool,
}

impl Store for FakeStore {
    fn load_secrets(&mut self) -> Secrets {
        self.secrets.clone()
    }

    fn save_secrets(&mut self, secrets: &Secrets) -> Result<(), String> {
        if self.fail {
            return Err(String::from("storage error"));
        }
        self.secrets = secrets.clone();
        Ok(())
    }

    fn save_section(&mut self, section: Section, json: &str) -> Result<(), String> {
        if self.fail {
            return Err(String::from("storage error"));
        }
        self.sections.insert(section, String::from(json));
        self.saves.push(section);
        Ok(())
    }
}

#[derive(Default)]
struct FakePlatform {
    events: Vec<EventKind>,
    log: Vec<String>,
    rolled_back: bool,
    marked_valid: bool,
    crash: granite_core::crash::CrashState,
}

impl Platform for FakePlatform {
    fn fw_version(&self) -> String {
        String::from("0.1.0-test")
    }
    fn uptime_s(&self) -> u32 {
        42
    }
    fn boot_reason(&self) -> BootReason {
        BootReason::PowerOn
    }
    fn crash(&self) -> granite_core::crash::CrashState {
        self.crash.clone()
    }
    fn crash_ack(&mut self, clear: bool) {
        if clear {
            self.crash.clear();
        } else {
            self.crash.ack();
        }
    }
    fn free_heap(&self) -> u32 {
        123_456
    }
    fn net(&self) -> NetStatus {
        NetStatus {
            link_up: true,
            ip_mode: String::from("dhcp"),
            ip: String::from("192.168.1.10"),
            netmask: String::from("255.255.255.0"),
            gateway: String::from("192.168.1.1"),
            dns: vec![String::from("192.168.1.1")],
            hostname: String::from(DEVICE),
            dhcp_fallback: false,
            sntp_synced: true,
        }
    }
    fn mqtt(&self) -> MqttStatus {
        MqttStatus::default()
    }
    fn ota(&self) -> OtaStatus {
        OtaStatus {
            running: String::from("ota_0"),
            state: String::from("valid"),
            pending_verify: false,
            validate_left_s: None,
            slots: vec![SlotInfo {
                label: String::from("ota_0"),
                state: SlotState::Running,
                version: String::from("0.1.0-test"),
                commit: Some(String::from("a867b9c")),
                size: 3_997_696,
                ..SlotInfo::default()
            }],
            key_id: String::from("deadbeef"),
            rollback_available: true,
        }
    }
    fn log_tail(&self, lines: usize) -> Vec<String> {
        self.log.iter().rev().take(lines).rev().cloned().collect()
    }
    fn ota_rollback(&mut self) -> Result<(), String> {
        self.rolled_back = true;
        Ok(())
    }
    fn ota_mark_valid(&mut self) -> Result<(), String> {
        self.marked_valid = true;
        Ok(())
    }
    fn event(&mut self, kind: EventKind) {
        self.events.push(kind);
    }
}

impl FakePlatform {
    fn security_events(&self) -> Vec<String> {
        self.events
            .iter()
            .filter_map(|e| match e {
                EventKind::Security { what, .. } => Some(what.clone()),
                _ => None,
            })
            .collect()
    }
}

struct FakeIdentity {
    token: String,
    token_shown: bool,
    fleet_pem: String,
    cert_sha: String,
    good_sig: String,
}

impl Default for FakeIdentity {
    fn default() -> Self {
        FakeIdentity {
            token: String::from("AAAA-BBBB-CCCC-DDDD"),
            token_shown: false,
            fleet_pem: String::new(),
            cert_sha: "aa".repeat(32),
            good_sig: String::from("good-signature"),
        }
    }
}

impl Identity for FakeIdentity {
    fn device_id(&self) -> String {
        String::from(DEVICE)
    }
    fn mac(&self) -> String {
        String::from("aa:bb:cc:a1:b2:c3")
    }
    fn cert_sha256(&self) -> String {
        self.cert_sha.clone()
    }
    fn recovery_token_once(&mut self) -> Option<String> {
        if self.token_shown {
            None
        } else {
            self.token_shown = true;
            Some(self.token.clone())
        }
    }
    fn verify_recovery_token(&mut self, token: &str) -> bool {
        token == self.token
    }
    fn verify_fleet_sig(&self, message: &[u8], sig: &str) -> bool {
        !self.fleet_pem.is_empty()
            && sig == self.good_sig
            && message.ends_with(api::RECOVER_PURPOSE)
    }
    fn set_fleet_pubkey(&mut self, pem: &str) -> Result<(), String> {
        if !pem.contains("PUBLIC KEY") {
            return Err(String::from("not a PEM public key"));
        }
        self.fleet_pem = String::from(pem);
        Ok(())
    }
    fn set_device_cert(&mut self, cert_pem: &str, key_pem: &str) -> Result<(), String> {
        if !cert_pem.contains("CERTIFICATE") || !key_pem.contains("PRIVATE KEY") {
            return Err(String::from("not a PEM pair"));
        }
        self.cert_sha = "bb".repeat(32);
        Ok(())
    }
}

#[derive(Default)]
struct FakeNet {
    staged: Vec<(Section, String)>,
    confirmed: usize,
    reverted: usize,
    /// The section whose flash write fails.
    broken: Option<Section>,
}

impl NetControl for FakeNet {
    fn stage_and_apply(&mut self, section: Section, json: &str) -> Result<u32, String> {
        if self.broken == Some(section) {
            return Err(String::from("flash write failed"));
        }
        self.staged.push((section, String::from(json)));
        Ok(300)
    }
    fn confirm(&mut self) -> Result<bool, String> {
        if self.staged.is_empty() {
            return Ok(false);
        }
        if self.broken.is_some() {
            return Err(String::from("flash write failed"));
        }
        self.staged.clear();
        self.confirmed += 1;
        Ok(true)
    }
    fn revert(&mut self) -> bool {
        if self.staged.is_empty() {
            return false;
        }
        self.staged.clear();
        self.reverted += 1;
        true
    }
    fn staged(&self) -> Option<StagedInfo> {
        if self.staged.is_empty() {
            return None;
        }
        Some(StagedInfo {
            sections: self.staged.iter().map(|(s, _)| *s).collect(),
            seconds_left: 300,
        })
    }
}

#[derive(Default)]
struct FakeOta {
    written: Vec<u8>,
    begun: bool,
    aborted: bool,
}

impl OtaSink for FakeOta {
    fn begin(&mut self, _total_len: Option<u64>) -> Result<(), String> {
        self.begun = true;
        self.written.clear();
        Ok(())
    }
    fn write(&mut self, chunk: &[u8]) -> Result<(), String> {
        self.written.extend_from_slice(chunk);
        Ok(())
    }
    fn finish(&mut self) -> Result<OtaFinish, String> {
        if self.written.len() < 4 {
            return Err(String::from("image too short"));
        }
        Ok(OtaFinish {
            slot: String::from("ota_1"),
            bytes: self.written.len() as u64,
            reboot_required: true,
        })
    }
    fn abort(&mut self) {
        self.aborted = true;
        self.written.clear();
    }
}

/// Deterministic randomness: the tests need reproducible session ids.
#[derive(Default)]
struct SeqRng(u8);

impl Rng for SeqRng {
    fn fill(&mut self, out: &mut [u8]) {
        for b in out.iter_mut() {
            self.0 = self.0.wrapping_add(7);
            *b = self.0;
        }
    }
}

/// The real dispatcher over a fake expander, so a node action goes all
/// the way into the actuator queue.
struct CoreDispatcher {
    plane: PlaneClient,
    jobs: JobLog,
    rules: RuleEngine,
    config: Config,
    observed: Observed,
    effects: Vec<SideEffect>,
    seen: Vec<Command>,
    /// What this transport's `?wait=1` resolves to, and how often it was
    /// asked. `None` is the default implementation: "cannot wait".
    wait_result: Option<Result<String, String>>,
    waits: usize,
}

impl CoreDispatcher {
    fn new() -> Self {
        let config = Config::default();
        CoreDispatcher {
            plane: PlaneClient::new(1),
            jobs: JobLog::new(),
            rules: RuleEngine::with_rules(config.rules.rules.clone()),
            config,
            observed: snapshot(),
            effects: Vec::new(),
            seen: Vec::new(),
            wait_result: None,
            waits: 0,
        }
    }
}

impl Dispatcher for CoreDispatcher {
    fn dispatch(&mut self, cmd: &Command) -> Reply {
        self.seen.push(cmd.clone());
        let mut ctx = DispatchCtx {
            now_ms: 1_000,
            device_id: DEVICE,
            observed: &self.observed,
            plane: &mut self.plane,
            jobs: &mut self.jobs,
            rules: &mut self.rules,
            config: &mut self.config,
            staged: &[],
            verify_sig: None,
        };
        let out = dispatch(cmd, &mut ctx);
        self.effects.extend(out.effects);
        out.reply
    }

    fn wait_for(&mut self, cmd: &Command, timeout_ms: u32) -> Option<Reply> {
        self.waits += 1;
        assert_eq!(timeout_ms, api::ACTION_WAIT_MS);
        match self.wait_result.clone()? {
            Ok(result) => Some(Reply::ok(&cmd.id, result)),
            Err(error) => Some(Reply::err(&cmd.id, error)),
        }
    }
}

/// Everything a request needs, in one owned bundle.
struct Rig {
    now_ms: u64,
    config: Config,
    observed: Observed,
    auth: AuthState,
    store: FakeStore,
    platform: FakePlatform,
    identity: FakeIdentity,
    net: FakeNet,
    ota: FakeOta,
    rng: SeqRng,
    commands: CoreDispatcher,
}

impl Rig {
    fn new() -> Self {
        Rig {
            now_ms: 10_000,
            config: Config::default(),
            observed: snapshot(),
            // A fixed boot id, so the command ids this file asserts on
            // are the same on every run (ADR 0009 component 4).
            auth: AuthState::with_boot_id(BOOT),
            store: FakeStore::default(),
            platform: FakePlatform::default(),
            identity: FakeIdentity::default(),
            net: FakeNet::default(),
            ota: FakeOta::default(),
            rng: SeqRng::default(),
            commands: CoreDispatcher::new(),
        }
    }

    fn go(&mut self, req: ApiRequest) -> api::ApiResponse {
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
            commands: &mut self.commands,
        };
        api::handle(req, &mut ctx)
    }

    /// Run first setup and log in; returns the session cookie value.
    fn setup(&mut self) -> String {
        let r = self.go(ApiRequest::new(Method::Post, "/api/v1/security/password")
            .with_body(br#"{"password":"correct horse"}"#));
        assert_eq!(r.status, 200, "{:?}", body_text(&r));
        let r = self.go(ApiRequest::new(Method::Post, "/api/v1/session")
            .with_body(br#"{"password":"correct horse"}"#));
        assert_eq!(r.status, 200, "{:?}", body_text(&r));
        let cookie = r.set_cookie.clone().expect("a session cookie");
        cookie
            .split(';')
            .next()
            .unwrap()
            .split_once('=')
            .unwrap()
            .1
            .to_string()
    }
}

fn body_text(r: &api::ApiResponse) -> String {
    match &r.body {
        Body::Bytes(b) => String::from_utf8_lossy(b).into_owned(),
        Body::Empty => String::new(),
        Body::Stream(k) => format!("{k:?}"),
    }
}

fn body_json(r: &api::ApiResponse) -> serde_json::Value {
    serde_json::from_str(&body_text(r)).expect("a JSON body")
}

// ---------------------------------------------------------------------
// Route matching
// ---------------------------------------------------------------------

#[test]
fn routes_match_the_table() {
    assert_eq!(api::route_of("/id"), Some(Route::Id));
    assert_eq!(api::route_of("/recover"), Some(Route::Recover));
    assert_eq!(api::route_of("/api/v1/session"), Some(Route::Session));
    assert_eq!(api::route_of("/api/v1/status"), Some(Route::Status));
    assert_eq!(api::route_of("/api/v1/state/"), Some(Route::State));
    assert_eq!(
        api::route_of("/api/v1/nodes/3/force_off"),
        Some(Route::NodeAction {
            target: granite_core::Target::Node(3),
            action: CommandKind::ForceOff
        })
    );
    assert_eq!(
        api::route_of("/api/v1/nodes/all/on_all"),
        Some(Route::NodeAction {
            target: granite_core::Target::All,
            action: CommandKind::OnAll
        })
    );
    // The new verbs and the new targets (ADR 0004 decisions 4 and 7).
    assert_eq!(
        api::route_of("/api/v1/nodes/plane1.unit2/unit_reset"),
        Some(Route::NodeAction {
            target: granite_core::Target::Unit { plane: 1, unit: 2 },
            action: CommandKind::UnitReset
        })
    );
    assert_eq!(
        api::route_of("/api/v1/nodes/plane3/plane_reboot"),
        Some(Route::NodeAction {
            target: granite_core::Target::Plane(3),
            action: CommandKind::PlaneReboot
        })
    );
    assert_eq!(
        api::route_of("/api/v1/nodes/40/clear_latch"),
        Some(Route::NodeAction {
            target: granite_core::Target::Node(40),
            action: CommandKind::ClearLatch
        })
    );
    assert_eq!(api::route_of("/api/v1/planes"), Some(Route::Planes));
    assert_eq!(api::route_of("/api/v1/planes/2"), Some(Route::Plane(2)));
    assert_eq!(
        api::route_of("/api/v1/planes/7/log"),
        Some(Route::PlaneLog(7))
    );
    assert_eq!(
        api::route_of("/api/v1/planes/0/units"),
        Some(Route::PlaneUnits(0))
    );
    assert_eq!(
        api::route_of("/api/v1/config/net"),
        Some(Route::ConfigSection(Section::Net))
    );
    assert_eq!(
        api::route_of("/api/v1/config/export"),
        Some(Route::ConfigExport)
    );
    assert_eq!(
        api::route_of("/api/v1/rules/7/ack"),
        Some(Route::RuleAck(7))
    );
    assert_eq!(
        api::route_of("/api/v1/firmware/mark-valid"),
        Some(Route::FirmwareMarkValid)
    );
    assert_eq!(
        api::route_of("/api/v1/security/tokens/deploy"),
        Some(Route::Token(String::from("deploy")))
    );
    // The switch read routes (ADR 0006 component 23).
    assert_eq!(
        api::route_of("/api/v1/switch/ports"),
        Some(Route::SwitchPorts)
    );
    assert_eq!(
        api::route_of("/api/v1/switch/hosts"),
        Some(Route::SwitchHosts)
    );
    assert_eq!(api::route_of("/api/v1/switch"), None);
    assert_eq!(api::route_of("/api/v1/switch/nope"), None);
    assert_eq!(api::route_of("/api/v1/log/tail"), Some(Route::LogTail));
    // The coredump download (ADR 0001 component 27): a known route, and
    // one no unauthenticated request may have.
    assert_eq!(api::route_of("/api/v1/coredump"), Some(Route::Coredump));
    assert_eq!(
        api::access_of(&Route::Coredump),
        api::Access::Authed,
        "the raw dump is admin-only"
    );
    // The crash record (ADR 0007 component 3), admin-only like the dump.
    assert_eq!(api::route_of("/api/v1/crash"), Some(Route::Crash));
    assert_eq!(api::route_of("/api/v1/crash/ack"), Some(Route::CrashAck));
    assert_eq!(api::access_of(&Route::Crash), api::Access::Authed);
    assert_eq!(api::access_of(&Route::CrashAck), api::Access::Authed);
    assert_eq!(
        api::route_of("/api/v1/security/mqtt-credentials"),
        Some(Route::MqttCredentials)
    );

    // Unknown API paths are 404, not assets.
    assert_eq!(api::route_of("/api/v1/nope"), None);
    assert_eq!(api::route_of("/api/v2/status"), None);
    assert_eq!(api::route_of("/api/v1/nodes/65/on"), None);
    assert_eq!(api::route_of("/api/v1/nodes/3/explode"), None);
    assert_eq!(
        api::route_of("/api/v1/nodes/3/config_get"),
        None,
        "only the plane verbs are node actions"
    );
    assert_eq!(api::route_of("/api/v1/planes/8"), None);
    assert_eq!(api::route_of("/api/v1/config/nosuch"), None);

    // Everything else is an asset, and traversal is stripped.
    assert_eq!(
        api::route_of("/"),
        Some(Route::Asset(String::from("/index.html")))
    );
    assert_eq!(
        api::route_of("/app.js"),
        Some(Route::Asset(String::from("/app.js")))
    );
    assert_eq!(
        api::route_of("/../../etc/passwd"),
        Some(Route::Asset(String::from("/etc/passwd")))
    );
}

#[test]
fn only_identity_recovery_login_and_assets_are_public() {
    for path in ["/id", "/recover", "/api/v1/session", "/style.css"] {
        let route = api::route_of(path).unwrap();
        assert_eq!(access_name(&route), "public", "{path}");
    }
    assert_eq!(
        access_of_path("/api/v1/security/password"),
        Access::PasswordSetup
    );
    for path in [
        "/api/v1/status",
        "/api/v1/state",
        "/api/v1/cmd",
        "/api/v1/nodes/1/on",
        "/api/v1/planes",
        "/api/v1/planes/0",
        "/api/v1/config/net",
        "/api/v1/config/export",
        "/api/v1/rules",
        "/api/v1/firmware/upload",
        "/api/v1/reboot",
        "/api/v1/factory-reset",
        "/api/v1/security/tokens",
        "/api/v1/security/fleet-key",
        "/api/v1/security/cert",
        "/api/v1/security/modbus-allowlist",
        "/api/v1/security/mqtt-credentials",
        "/api/v1/switch/ports",
        "/api/v1/switch/hosts",
        "/api/v1/log/tail",
    ] {
        assert_eq!(access_of_path(path), Access::Authed, "{path}");
    }
}

fn access_of_path(path: &str) -> Access {
    api::access_of(&api::route_of(path).unwrap())
}

fn access_name(route: &Route) -> &'static str {
    match api::access_of(route) {
        Access::Public => "public",
        Access::PasswordSetup => "password-setup",
        Access::Authed => "authed",
    }
}

// ---------------------------------------------------------------------
// The auth gate
// ---------------------------------------------------------------------

#[test]
fn first_boot_refuses_everything_but_the_password() {
    let mut rig = Rig::new();

    // No password yet: the data routes say so with a 403, not a 401, so
    // the page can tell "set a password" from "log in".
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/status"));
    assert_eq!(r.status, 403);
    assert!(body_text(&r).contains("no admin password"));

    // /id works and reports first setup.
    let r = rig.go(ApiRequest::new(Method::Get, "/id"));
    assert_eq!(r.status, 200);
    let id = body_json(&r);
    assert_eq!(id["device"], DEVICE);
    assert_eq!(id["boot"], BOOT, "this run's boot id (ADR 0009)");
    assert_eq!(id["password_set"], false);
    assert!(id["nonce"].as_str().unwrap().len() >= 32);
    assert_eq!(id["cert_sha256"].as_str().unwrap().len(), 64);

    // A short password is refused.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/security/password")
        .with_body(br#"{"password":"x"}"#));
    assert_eq!(r.status, 400);

    // Setting it returns the recovery token exactly once.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/security/password")
        .with_body(br#"{"password":"correct horse"}"#));
    assert_eq!(r.status, 200);
    let v = body_json(&r);
    assert_eq!(v["first_boot"], true);
    assert_eq!(v["recovery_token"], "AAAA-BBBB-CCCC-DDDD");
    assert!(rig.config.sec.admin_password_set);
    assert!(rig.store.saves.contains(&Section::Sec));
    assert!(!rig.store.secrets.admin_hash.is_empty());
    assert_eq!(rig.store.secrets.admin_iters, api::PBKDF2_ITERS);
    assert_eq!(rig.store.secrets.admin_salt.len(), api::SALT_BYTES * 2);

    // Now the same route needs authentication, and the token is gone.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/security/password")
        .with_body(br#"{"password":"another one"}"#));
    assert_eq!(r.status, 401);

    // And the data routes answer 401 instead of 403.
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/status"));
    assert_eq!(r.status, 401);

    assert_eq!(rig.platform.security_events(), vec!["password_set"]);
}

#[test]
fn session_and_bearer_token_both_authenticate() {
    let mut rig = Rig::new();
    let session = rig.setup();

    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/status")
            .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 200);

    // A token is returned once and stored hashed.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/security/tokens")
        .with_auth(Auth::Session(session.clone()))
        .with_body(br#"{"name":"deploy"}"#));
    assert_eq!(r.status, 200);
    let token = body_json(&r)["token"].as_str().unwrap().to_string();
    assert_eq!(token.len(), api::TOKEN_BYTES * 2);
    assert!(rig.store.secrets.api_tokens.iter().all(|t| t.hash != token));

    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/state").with_auth(Auth::Bearer(token.clone())));
    assert_eq!(r.status, 200);

    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/state")
        .with_auth(Auth::Bearer(String::from("00") + &token[2..])));
    assert_eq!(r.status, 401);

    // The list never shows the secret.
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/security/tokens")
        .with_auth(Auth::Session(session.clone())));
    let listed = body_text(&r);
    assert!(listed.contains("deploy"));
    assert!(!listed.contains(&token));

    // Deleting it takes the access away.
    let r = rig.go(
        ApiRequest::new(Method::Delete, "/api/v1/security/tokens/deploy")
            .with_auth(Auth::Session(session)),
    );
    assert_eq!(r.status, 200);
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/state").with_auth(Auth::Bearer(token)));
    assert_eq!(r.status, 401);
}

#[test]
fn logout_drops_the_session() {
    let mut rig = Rig::new();
    let session = rig.setup();
    let r = rig.go(ApiRequest::new(Method::Delete, "/api/v1/session")
        .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 200);
    assert!(r.set_cookie.unwrap().contains("Max-Age=0"));
    let r =
        rig.go(ApiRequest::new(Method::Get, "/api/v1/status").with_auth(Auth::Session(session)));
    assert_eq!(r.status, 401);
}

#[test]
fn five_bad_logins_lock_the_login_out_for_a_minute() {
    let mut rig = Rig::new();
    let _ = rig.setup();
    assert_eq!(rig.config.sec.max_login_fails, 5);

    for attempt in 1..=4 {
        let r = rig
            .go(ApiRequest::new(Method::Post, "/api/v1/session")
                .with_body(br#"{"password":"wrong"}"#));
        assert_eq!(r.status, 401, "attempt {attempt}");
    }
    let r = rig
        .go(ApiRequest::new(Method::Post, "/api/v1/session").with_body(br#"{"password":"wrong"}"#));
    assert_eq!(r.status, 401);

    // Locked out now, even with the right password.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/session")
        .with_body(br#"{"password":"correct horse"}"#));
    assert_eq!(r.status, 429);
    assert!(body_text(&r).contains("locked out"));

    // The lockout expires after sec.lockout_s.
    rig.now_ms += u64::from(rig.config.sec.lockout_s) * 1000 + 1;
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/session")
        .with_body(br#"{"password":"correct horse"}"#));
    assert_eq!(r.status, 200);

    let events = rig.platform.security_events();
    assert_eq!(events.iter().filter(|e| *e == "login_failed").count(), 4);
    assert_eq!(events.iter().filter(|e| *e == "login_lockout").count(), 1);
}

// ---------------------------------------------------------------------
// Commands
// ---------------------------------------------------------------------

#[test]
fn wait_one_turns_an_accepted_node_action_into_its_outcome() {
    let mut rig = Rig::new();
    let session = rig.setup();

    // Without ?wait=1 the reply is the queue ack and nothing waits.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/nodes/1/on")
        .with_auth(Auth::Session(session.clone()))
        .with_body(b"{}"));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert_eq!(body_json(&r)["result"], "accepted");
    assert_eq!(rig.commands.waits, 0);

    // With ?wait=1 the handler asks the transport to wait, and a
    // transport that cannot keeps the `accepted` reply.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/nodes/2/on")
        .with_query("wait=1")
        .with_auth(Auth::Session(session.clone()))
        .with_body(b"{}"));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert_eq!(body_json(&r)["result"], "accepted");
    assert_eq!(rig.commands.waits, 1);

    // A transport that can wait answers with the outcome: a failure is
    // the same client error a refusal already is.
    rig.commands.wait_result = Some(Err(String::from("failed: not_present")));
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/nodes/3/on")
        .with_query("wait=1")
        .with_auth(Auth::Session(session.clone()))
        .with_body(b"{}"));
    assert_eq!(r.status, 400, "{}", body_text(&r));
    assert_eq!(body_json(&r)["ok"], false);
    assert_eq!(body_json(&r)["error"], "failed: not_present");
    assert_eq!(rig.commands.waits, 2);

    // And a success carries the job's own outcome.
    rig.commands.wait_result = Some(Ok(String::from("done")));
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/nodes/4/on")
        .with_query("wait=true")
        .with_auth(Auth::Session(session))
        .with_body(b"{}"));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert_eq!(body_json(&r)["result"], "done");
    assert_eq!(rig.commands.waits, 3);
}

#[test]
fn a_node_action_becomes_the_same_command_mqtt_takes() {
    let mut rig = Rig::new();
    let session = rig.setup();

    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/nodes/3/press")
        .with_auth(Auth::Session(session.clone()))
        .with_body(br#"{"switch":"rst","duration_ms":250}"#));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let cmd = rig.commands.seen.last().unwrap().clone();
    assert_eq!(cmd.action.as_str(), "press");
    assert_eq!(cmd.target, granite_core::Target::Node(3));
    assert_eq!(cmd.args.duration_ms, Some(250));
    assert_eq!(body_json(&r)["ok"], true);
    // The id the API made carries this run's boot id, and `n` counts
    // from 1 within the boot (ADR 0009 component 4).
    assert_eq!(cmd.id, format!("api-{BOOT}-1"));
    assert_eq!(body_json(&r)["id"], format!("api-{BOOT}-1"));
    assert_eq!(body_json(&r)["outcome"], "accepted");

    // The raw command route takes the MQTT payload byte for byte, and
    // an id a client brings itself is used as given.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/cmd")
        .with_auth(Auth::Session(session.clone()))
        .with_body(br#"{"v":1,"id":"c-7","action":"on","target":2,"args":{}}"#));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert_eq!(body_json(&r)["id"], "c-7");
    // A raw command with no id of its own gets the next API id.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/cmd")
        .with_auth(Auth::Session(session.clone()))
        .with_body(br#"{"v":1,"id":"","action":"on","target":2,"args":{}}"#));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert_eq!(body_json(&r)["id"], format!("api-{BOOT}-2"));

    // A refused action is a client error, with the reason in the ack:
    // node 5 is on a plane that does not answer.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/nodes/20/reset")
        .with_auth(Auth::Session(session.clone()))
        .with_body(b"{}"));
    assert_eq!(r.status, 400);
    assert_eq!(body_json(&r)["ok"], false);

    // reboot, probe scan and rule ack all go through the dispatcher.
    for (path, want) in [
        ("/api/v1/reboot", SideEffect::Reboot),
        ("/api/v1/probes/scan", SideEffect::ProbeScan),
    ] {
        let r =
            rig.go(ApiRequest::new(Method::Post, path).with_auth(Auth::Session(session.clone())));
        assert_eq!(r.status, 200, "{path}");
        assert!(rig.commands.effects.contains(&want), "{path}");
    }
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/rules/1/ack")
        .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 200);
    assert_eq!(rig.commands.seen.last().unwrap().args.rule, Some(1));
}

#[test]
fn factory_reset_needs_the_device_id() {
    let mut rig = Rig::new();
    let session = rig.setup();

    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/factory-reset")
        .with_auth(Auth::Session(session.clone()))
        .with_body(br#"{"confirm":"granite-wrong"}"#));
    assert_eq!(r.status, 400);
    assert!(!rig.commands.effects.contains(&SideEffect::FactoryReset));

    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/factory-reset")
        .with_auth(Auth::Session(session))
        .with_body(format!(r#"{{"confirm":"{DEVICE}"}}"#)));
    assert_eq!(r.status, 200);
    assert!(rig.commands.effects.contains(&SideEffect::FactoryReset));
}

// ---------------------------------------------------------------------
// Configuration
// ---------------------------------------------------------------------

#[test]
fn a_net_section_put_goes_through_stage_and_confirm() {
    let mut rig = Rig::new();
    let session = rig.setup();

    let body = br#"{"ip_mode":"static","address":"192.168.1.10/24","gateway":"192.168.1.1"}"#;
    let r = rig.go(ApiRequest::new(Method::Put, "/api/v1/config/net")
        .with_auth(Auth::Session(session.clone()))
        .with_body(body));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    assert_eq!(v["staged"], true);
    assert_eq!(v["confirm_s"], 300);
    assert_eq!(rig.net.staged.len(), 1);
    assert_eq!(rig.net.staged[0].0, Section::Net);
    // Staged, not written: the store never saw the net section.
    assert!(!rig.store.saves.contains(&Section::Net));
    assert_eq!(rig.config.net.address, "192.168.1.10/24");

    // The status page shows what is waiting.
    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/status")
            .with_auth(Auth::Session(session.clone())));
    assert_eq!(body_json(&r)["staged"]["seconds_left"], 300);

    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/config/confirm")
        .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 200);
    assert_eq!(rig.net.confirmed, 1);

    // A second confirm has nothing to confirm.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/config/confirm")
        .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 409);

    // A nodes section is not reachability-affecting: straight through.
    let r = rig.go(ApiRequest::new(Method::Put, "/api/v1/config/nodes")
        .with_auth(Auth::Session(session.clone()))
        .with_body(br#"{"t_probe_s":30}"#));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert_eq!(body_json(&r)["staged"], false);
    assert!(rig.store.saves.contains(&Section::Nodes));
    assert_eq!(rig.config.nodes.t_probe_s, 30);

    // An invalid section is refused before anything is written.
    let r = rig.go(ApiRequest::new(Method::Put, "/api/v1/config/net")
        .with_auth(Auth::Session(session))
        .with_body(br#"{"ip_mode":"static","address":""}"#));
    assert_eq!(r.status, 400);
    assert!(body_text(&r).contains("net.address"));
    assert!(rig.net.staged.is_empty());
}

#[test]
fn export_contains_the_config_and_no_secrets() {
    let mut rig = Rig::new();
    let session = rig.setup();
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/security/tokens")
        .with_auth(Auth::Session(session.clone()))
        .with_body(br#"{"name":"deploy"}"#));
    let token = body_json(&r)["token"].as_str().unwrap().to_string();
    rig.store.secrets.mqtt_password = String::from("brokerpassword");
    rig.store.secrets.device_key_pem = String::from("-----BEGIN PRIVATE KEY-----");

    let r =
        rig.go(
            ApiRequest::new(Method::Get, "/api/v1/config/export").with_auth(Auth::Session(session))
        );
    assert_eq!(r.status, 200);
    let text = body_text(&r);
    assert!(
        r.headers
            .iter()
            .any(|(k, v)| *k == "Content-Disposition" && v.contains(DEVICE))
    );
    for secret in [
        "admin_hash",
        "admin_salt",
        "api_tokens",
        "mqtt_password",
        "brokerpassword",
        "recovery_token",
        "device_key_pem",
        "PRIVATE KEY",
        &token,
        &rig.store.secrets.admin_hash,
    ] {
        assert!(!text.contains(secret), "export leaked {secret}");
    }
    // It is a usable config document.
    let round = Config::import_json(&text).expect("the export imports again");
    assert_eq!(round.schema_version, rig.config.schema_version);
}

#[test]
fn import_stages_the_reachability_sections_and_saves_the_rest() {
    let mut rig = Rig::new();
    let session = rig.setup();
    let mut next = rig.config.clone();
    next.net.hostname = String::from("granite-lab");
    next.nodes.t_probe_s = 20;
    next.sys.timezone = String::from("Europe/Brussels");
    let doc = next.export_json().unwrap();

    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/config/import")
        .with_auth(Auth::Session(session))
        .with_body(doc));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    let staged: Vec<String> = serde_json::from_value(v["staged"].clone()).unwrap();
    let saved: Vec<String> = serde_json::from_value(v["saved"].clone()).unwrap();
    assert_eq!(staged, vec!["net"]);
    assert!(saved.contains(&String::from("nodes")));
    assert!(saved.contains(&String::from("sys")));
    assert_eq!(rig.config.net.hostname, "granite-lab");
}

/// Audit F1: a confirm answered success whatever the flash said.
#[test]
fn a_confirm_that_was_not_stored_is_an_error() {
    let mut rig = Rig::new();
    let session = rig.setup();
    rig.net.staged.push((Section::Net, String::from("{}")));
    rig.net.broken = Some(Section::Net);
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/config/confirm")
        .with_auth(Auth::Session(session)));
    assert_eq!(r.status, 500, "{}", body_text(&r));
    assert_eq!(rig.net.staged.len(), 1);
}

/// Audit F1: an import that fails half way left the first sections staged
/// and the live configuration without them.
#[test]
fn an_import_that_fails_half_way_keeps_live_what_it_staged() {
    let mut rig = Rig::new();
    let session = rig.setup();
    let mut next = rig.config.clone();
    next.net.hostname = String::from("granite-lab");
    next.mqtt.topic_root = String::from("lab");
    let doc = next.export_json().unwrap();
    rig.net.broken = Some(Section::Mqtt);

    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/config/import")
        .with_auth(Auth::Session(session))
        .with_body(doc));
    assert_eq!(r.status, 500, "{}", body_text(&r));
    assert_eq!(rig.net.staged.len(), 1);
    assert_eq!(rig.config.net.hostname, "granite-lab", "staged, so live");
    assert_ne!(rig.config.mqtt.topic_root, "lab", "not staged, so not live");
}

#[test]
fn rules_round_trip_as_a_section_or_a_bare_array() {
    let mut rig = Rig::new();
    let session = rig.setup();

    let r =
        rig.go(
            ApiRequest::new(Method::Get, "/api/v1/rules").with_auth(Auth::Session(session.clone()))
        );
    assert_eq!(r.status, 200);
    let got = body_json(&r);
    assert_eq!(got["rules"].as_array().unwrap().len(), 3);

    let mut rules = got["rules"].clone();
    rules[0]["enabled"] = serde_json::Value::Bool(true);
    let r = rig.go(ApiRequest::new(Method::Put, "/api/v1/rules")
        .with_auth(Auth::Session(session.clone()))
        .with_body(serde_json::to_vec(&rules).unwrap()));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert!(rig.config.rules.rules[0].enabled);
    assert!(rig.store.saves.contains(&Section::Rules));

    // A duplicate rule id is refused by the config validator.
    let dup = serde_json::json!([
        {"id": 1, "source": "probe_max", "op": ">", "threshold": 1, "action": "event", "target": "all"},
        {"id": 1, "source": "probe_max", "op": ">", "threshold": 2, "action": "event", "target": "all"},
    ]);
    let r = rig.go(ApiRequest::new(Method::Put, "/api/v1/rules")
        .with_auth(Auth::Session(session))
        .with_body(serde_json::to_vec(&dup).unwrap()));
    assert_eq!(r.status, 400);
    assert!(body_text(&r).contains("duplicate rule id"));
}

#[test]
fn the_modbus_allowlist_is_required_before_the_server_turns_on() {
    let mut rig = Rig::new();
    let session = rig.setup();

    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/modbus-allowlist")
            .with_auth(Auth::Session(session.clone()))
            .with_body(br#"{"enabled":true,"allow":[]}"#),
    );
    assert_eq!(r.status, 400);
    assert!(body_text(&r).contains("allow"));

    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/modbus-allowlist")
            .with_auth(Auth::Session(session.clone()))
            .with_body(br#"{"enabled":true,"allow":["10.0.0.0/8"]}"#),
    );
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert!(rig.config.sec.modbus.enabled);

    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/security/modbus-allowlist")
            .with_auth(Auth::Session(session)),
    );
    assert_eq!(body_json(&r)["allow"][0], "10.0.0.0/8");
}

// ---------------------------------------------------------------------
// Security, firmware, recovery
// ---------------------------------------------------------------------

#[test]
fn the_fleet_key_and_the_device_cert_are_validated_before_storage() {
    let mut rig = Rig::new();
    let session = rig.setup();

    let r = rig.go(ApiRequest::new(Method::Put, "/api/v1/security/fleet-key")
        .with_auth(Auth::Session(session.clone()))
        .with_body(br#"{"pem":"garbage"}"#));
    assert_eq!(r.status, 400);
    assert!(rig.config.sec.fleet_recovery_pubkey_pem.is_empty());

    let r = rig.go(ApiRequest::new(Method::Put, "/api/v1/security/fleet-key")
        .with_auth(Auth::Session(session.clone()))
        .with_body(br#"{"pem":"-----BEGIN PUBLIC KEY-----\nxx\n-----END PUBLIC KEY-----\n"}"#));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert!(
        rig.config
            .sec
            .fleet_recovery_pubkey_pem
            .contains("PUBLIC KEY")
    );

    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/cert")
            .with_auth(Auth::Session(session))
            .with_body(
                br#"{"cert_pem":"-----BEGIN CERTIFICATE-----x","key_pem":"-----BEGIN PRIVATE KEY-----y"}"#,
            ),
    );
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert_eq!(body_json(&r)["cert_sha256"], "bb".repeat(32));
}

#[test]
fn mqtt_credentials_land_in_the_secrets_and_the_username_in_the_config() {
    let mut rig = Rig::new();
    let session = rig.setup();
    let auth = Auth::Session(session);

    // A password and a username in one call: the password is a secret,
    // the username is public material in the `mqtt` section.
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/mqtt-credentials")
            .with_auth(auth.clone())
            .with_body(br#"{"username":"granite-1","password":"s3cret"}"#),
    );
    assert_eq!(r.status, 204, "{}", body_text(&r));
    assert!(r.body.is_empty());
    assert_eq!(rig.store.secrets.mqtt_password, "s3cret");
    assert_eq!(rig.config.mqtt.username, "granite-1");
    assert!(rig.store.saves.contains(&Section::Mqtt));
    assert!(
        rig.platform
            .security_events()
            .contains(&String::from("mqtt_credentials_set"))
    );

    // A client certificate without its key is refused; the pair is not.
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/mqtt-credentials")
            .with_auth(auth.clone())
            .with_body(br#"{"client_cert_pem":"-----BEGIN CERTIFICATE-----x"}"#),
    );
    assert_eq!(r.status, 400, "{}", body_text(&r));
    assert!(rig.store.secrets.mqtt_client_cert_pem.is_empty());

    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/mqtt-credentials")
            .with_auth(auth.clone())
            .with_body(
                br#"{"client_cert_pem":"-----BEGIN CERTIFICATE-----x",
                     "client_key_pem":"-----BEGIN PRIVATE KEY-----y"}"#,
            ),
    );
    assert_eq!(r.status, 204, "{}", body_text(&r));
    assert!(
        rig.store
            .secrets
            .mqtt_client_cert_pem
            .contains("CERTIFICATE")
    );
    assert!(
        rig.store
            .secrets
            .mqtt_client_key_pem
            .contains("PRIVATE KEY")
    );
    // The password set earlier survived a call that did not mention it.
    assert_eq!(rig.store.secrets.mqtt_password, "s3cret");

    // An empty body changes nothing, and a non-string field is a 400.
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/mqtt-credentials")
            .with_auth(auth.clone())
            .with_body(b"{}"),
    );
    assert_eq!(r.status, 400, "{}", body_text(&r));
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/mqtt-credentials")
            .with_auth(auth.clone())
            .with_body(br#"{"password":7}"#),
    );
    assert_eq!(r.status, 400, "{}", body_text(&r));

    // An explicit empty string clears a stored secret.
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/mqtt-credentials")
            .with_auth(auth.clone())
            .with_body(br#"{"password":""}"#),
    );
    assert_eq!(r.status, 204, "{}", body_text(&r));
    assert!(rig.store.secrets.mqtt_password.is_empty());

    // Unauthenticated callers get nowhere.
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/mqtt-credentials")
            .with_body(br#"{"password":"nope"}"#),
    );
    assert_eq!(r.status, 401);
    assert!(rig.store.secrets.mqtt_password.is_empty());
}

#[test]
fn recovery_takes_a_token_or_a_fleet_signature_once_a_minute() {
    let mut rig = Rig::new();
    let session = rig.setup();
    let r = rig.go(ApiRequest::new(Method::Put, "/api/v1/security/fleet-key")
        .with_auth(Auth::Session(session))
        .with_body(br#"{"pem":"-----BEGIN PUBLIC KEY-----\nxx\n-----END PUBLIC KEY-----\n"}"#));
    assert_eq!(r.status, 200);

    // A wrong token is rejected and logged.
    let r = rig.go(ApiRequest::new(Method::Post, "/recover").with_body(br#"{"token":"NOPE"}"#));
    assert_eq!(r.status, 403);
    assert!(!rig.commands.effects.contains(&SideEffect::FactoryReset));

    // The rate limit is one attempt per minute.
    let r = rig.go(ApiRequest::new(Method::Post, "/recover").with_body(br#"{"token":"NOPE"}"#));
    assert_eq!(r.status, 429);

    // A fleet signature needs a fresh nonce from /id.
    rig.now_ms += api::RECOVER_INTERVAL_MS;
    let r = rig.go(ApiRequest::new(Method::Get, "/id"));
    let nonce = body_json(&r)["nonce"].as_str().unwrap().to_string();
    let body = format!(r#"{{"device":"{DEVICE}","nonce":"{nonce}","sig":"good-signature"}}"#);
    let r = rig.go(ApiRequest::new(Method::Post, "/recover").with_body(body.clone()));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert!(rig.commands.effects.contains(&SideEffect::FactoryReset));

    // The nonce is single use.
    rig.now_ms += api::RECOVER_INTERVAL_MS;
    let r = rig.go(ApiRequest::new(Method::Post, "/recover").with_body(body));
    assert_eq!(r.status, 403);
    assert!(body_text(&r).contains("nonce"));

    // And the per-device token works.
    rig.now_ms += api::RECOVER_INTERVAL_MS;
    let r = rig
        .go(ApiRequest::new(Method::Post, "/recover")
            .with_body(br#"{"token":"AAAA-BBBB-CCCC-DDDD"}"#));
    assert_eq!(r.status, 200, "{}", body_text(&r));

    let events = rig.platform.security_events();
    assert_eq!(events.iter().filter(|e| *e == "recover_failed").count(), 2);
    assert_eq!(
        events.iter().filter(|e| *e == "recover_accepted").count(),
        2
    );
}

#[test]
fn a_firmware_upload_streams_into_the_sink() {
    let mut rig = Rig::new();
    let session = rig.setup();

    // Buffered body: begin, write, finish.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/firmware/upload")
        .with_auth(Auth::Session(session.clone()))
        .with_body(b"\xe9image-bytes"));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    assert_eq!(v["slot"], "ota_1");
    assert_eq!(v["reboot_required"], true);
    assert!(rig.ota.begun);

    // Streamed body: the transport reports what it pushed.
    rig.ota = FakeOta {
        written: b"\xe9image".to_vec(),
        begun: true,
        aborted: false,
    };
    let mut req = ApiRequest::new(Method::Post, "/api/v1/firmware/upload")
        .with_auth(Auth::Session(session.clone()));
    req.upload = Some(api::UploadOutcome {
        bytes: 6,
        error: None,
    });
    let r = rig.go(req);
    assert_eq!(r.status, 200, "{}", body_text(&r));

    // A failed stream aborts the image.
    let mut req = ApiRequest::new(Method::Post, "/api/v1/firmware/upload")
        .with_auth(Auth::Session(session.clone()));
    req.upload = Some(api::UploadOutcome {
        bytes: 3,
        error: Some(String::from("connection reset")),
    });
    let r = rig.go(req);
    assert_eq!(r.status, 500);
    assert!(rig.ota.aborted);

    // An empty body is a client error, and the slots are readable.
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/firmware/upload")
        .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 400);

    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/firmware")
            .with_auth(Auth::Session(session.clone())));
    assert_eq!(body_json(&r)["key_id"], "deadbeef");
    let slot = &body_json(&r)["slots"][0];
    assert_eq!(slot["state"], "running");
    assert_eq!(slot["version"], "0.1.0-test");
    assert_eq!(slot["commit"], "a867b9c");
    assert!(slot["built"].is_null());

    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/firmware/rollback")
        .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 200);
    assert!(rig.platform.rolled_back);

    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/firmware/mark-valid")
        .with_auth(Auth::Session(session)));
    assert_eq!(r.status, 200);
    assert!(rig.platform.marked_valid);
}

// ---------------------------------------------------------------------
// Shapes and transport contract
// ---------------------------------------------------------------------

#[test]
fn status_and_state_have_the_documented_shape() {
    let mut rig = Rig::new();
    let session = rig.setup();

    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/status")
            .with_auth(Auth::Session(session.clone())));
    let v = body_json(&r);
    for key in [
        "device",
        "mac",
        "fw",
        "cert_sha256",
        "boot_reason",
        "crash",
        "uptime_s",
        "free_heap",
        "state",
        "net",
        "mqtt",
        "ota",
        "modbus",
    ] {
        assert!(v.get(key).is_some(), "status is missing {key}");
    }
    assert_eq!(v["net"]["ip"], "192.168.1.10");
    assert_eq!(v["state"]["nodes"].as_array().unwrap().len(), 4);
    assert_eq!(v["state"]["planes"].as_array().unwrap().len(), 1);
    assert_eq!(v["ota"]["slots"][0]["label"], "ota_0");

    let r =
        rig.go(
            ApiRequest::new(Method::Get, "/api/v1/state").with_auth(Auth::Session(session.clone()))
        );
    let v = body_json(&r);
    assert_eq!(v["v"], 1);
    assert_eq!(v["nodes"][0]["node"], 1);
    assert_eq!(v["nodes"][0]["power"], "off");
    assert_eq!(v["nodes"][0]["host"], "unknown");

    let r =
        rig.go(
            ApiRequest::new(Method::Get, "/api/v1/nodes").with_auth(Auth::Session(session.clone()))
        );
    let v = body_json(&r);
    assert_eq!(v["settings"]["plane_update"], "manual");
    assert_eq!(v["nodes"].as_array().unwrap().len(), 4);
    assert_eq!(v["verbs"][0], "on");

    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/log/tail")
        .with_auth(Auth::Session(session))
        .with_query("lines=5"));
    assert_eq!(r.status, 200);
    assert_eq!(r.content_type, "text/plain; charset=utf-8");
}

#[test]
fn assets_are_streamed_and_methods_are_checked() {
    let mut rig = Rig::new();

    let r = rig.go(ApiRequest::new(Method::Get, "/"));
    assert_eq!(r.status, 200);
    assert_eq!(
        r.body,
        Body::Stream(StreamKind::Asset(String::from("/index.html")))
    );

    let r = rig.go(ApiRequest::new(Method::Post, "/index.html"));
    assert_eq!(r.status, 405);

    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/cmd"));
    assert_eq!(r.status, 403); // no password yet, so the gate speaks first

    let session = rig.setup();
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/cmd").with_auth(Auth::Session(session)));
    assert_eq!(r.status, 405);

    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/nope"));
    assert_eq!(r.status, 404);
}

#[test]
fn credentials_come_out_of_the_headers() {
    assert_eq!(
        Auth::from_headers(Some("a=1; granite_session=abc; b=2"), None),
        Auth::Session(String::from("abc"))
    );
    assert_eq!(
        Auth::from_headers(Some("granite_session=abc"), Some("Bearer tok")),
        Auth::Bearer(String::from("tok"))
    );
    assert_eq!(Auth::from_headers(None, None), Auth::None);
    assert_eq!(Auth::from_headers(Some("other=1"), None), Auth::None);
}

#[test]
fn a_new_token_is_stored_with_the_fast_hash() {
    let mut rig = Rig::new();
    let session = rig.setup();
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/security/tokens")
        .with_auth(Auth::Session(session))
        .with_body(br#"{"name":"deploy"}"#));
    let token = body_json(&r)["token"].as_str().unwrap().to_string();
    let salt = api::unhex(&rig.store.secrets.admin_salt).unwrap();
    assert_eq!(
        rig.store.secrets.api_tokens[0].hash,
        api::token_hash(token.as_bytes(), &salt)
    );
    assert!(
        rig.store.secrets.api_tokens[0]
            .hash
            .starts_with(api::TOKEN_HASH_PREFIX)
    );
}

#[test]
fn an_old_pbkdf2_token_still_works_and_is_rehashed() {
    let mut rig = Rig::new();
    rig.setup();
    let salt = api::unhex(&rig.store.secrets.admin_salt).unwrap();
    let token = "ab".repeat(api::TOKEN_BYTES);
    let iters = rig.store.secrets.admin_iters;
    rig.store
        .secrets
        .api_tokens
        .push(granite_core::config::ApiToken {
            name: String::from("old"),
            hash: api::pbkdf2_hex(token.as_bytes(), &salt, iters),
            created_s: 0,
        });

    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/state").with_auth(Auth::Bearer(token.clone())));
    assert_eq!(r.status, 200);
    assert_eq!(
        rig.store.secrets.api_tokens[0].hash,
        api::token_hash(token.as_bytes(), &salt),
        "rehashed on first use"
    );
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/state").with_auth(Auth::Bearer(token)));
    assert_eq!(r.status, 200);
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/state")
        .with_auth(Auth::Bearer("cd".repeat(api::TOKEN_BYTES))));
    assert_eq!(r.status, 401);
}

#[test]
fn pbkdf2_matches_the_documented_parameters() {
    let salt = api::unhex("00112233445566778899aabbccddeeff").unwrap();
    let hash = api::pbkdf2_hex(b"correct horse", &salt, api::PBKDF2_ITERS);
    assert_eq!(hash.len(), api::HASH_BYTES * 2);
    assert!(api::verify_hash(
        b"correct horse",
        "00112233445566778899aabbccddeeff",
        &hash,
        api::PBKDF2_ITERS
    ));
    assert!(!api::verify_hash(
        b"wrong horse",
        "00112233445566778899aabbccddeeff",
        &hash,
        api::PBKDF2_ITERS
    ));
    // A corrupt stored value fails closed instead of panicking.
    assert!(!api::verify_hash(b"x", "zz", &hash, api::PBKDF2_ITERS));
    assert!(!api::verify_hash(b"x", "00", "", api::PBKDF2_ITERS));
}

/// A snapshot with one plane and nodes 1-4 present: enough for the route
/// table and the command paths.
fn snapshot() -> Observed {
    let mut o = Observed::new();
    let mut plane = PlaneObs::of_plane(&Plane::new(0x30));
    plane.info_ms = 5;
    plane.ts_ms = 10;
    plane.units_present = 0b0011;
    plane.nodes_present = 0b0000_1111;
    plane.units = (0..4)
        .map(|unit| UnitObs {
            unit,
            present: unit < 2,
            ..UnitObs::default()
        })
        .collect();
    o.planes.push(plane);
    for node in 1..=4u8 {
        let (address, slot) = granite_core::plane::node_location(node).unwrap();
        let mut obs = NodeObs::unknown(node, address, slot);
        obs.present = true;
        obs.power = PowerState::Off;
        obs.host = HostState::Unknown;
        obs.ts_ms = 10;
        o.nodes.push(obs);
    }
    o
}

#[test]
fn the_plane_routes_report_the_planes_and_their_units() {
    let mut rig = Rig::new();
    let session = rig.setup();

    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/planes")
            .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    assert_eq!(v["planes"].as_array().unwrap().len(), 1);
    assert_eq!(v["planes"][0]["address"], 48);
    assert_eq!(v["update_policy"], "manual");

    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/planes/0")
            .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 200);
    let v = body_json(&r);
    assert_eq!(v["plane"]["plane"], 0);
    assert_eq!(v["nodes"].as_array().unwrap().len(), 4);

    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/planes/0/units")
        .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 200);
    assert_eq!(body_json(&r)["units"].as_array().unwrap().len(), 4);

    // The plane's own log ring (ADR 0004, "Plane log readout"): the
    // lines come from the plane client's cache - empty here, because
    // nothing has answered the client itself - and the read goes out as
    // the `plane_log` command, so HTTP and MQTT do the same thing.
    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/planes/0/log")
            .with_auth(Auth::Session(session.clone())),
    );
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    assert_eq!(v["plane"], 0);
    assert_eq!(v["lines"].as_array().unwrap().len(), 0);
    let seen = rig.commands.seen.last().cloned().expect("a command");
    assert_eq!(seen.action, CommandKind::PlaneLog);
    assert_eq!(seen.target, granite_core::Target::Plane(0));

    // A plane that does not answer is a 404, not an empty object.
    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/planes/5")
            .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 404);
    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/planes/5/log")
            .with_auth(Auth::Session(session)));
    assert_eq!(r.status, 404);
}

#[test]
fn the_new_verbs_reach_the_dispatcher() {
    let mut rig = Rig::new();
    let session = rig.setup();

    for (path, action, target) in [
        (
            "/api/v1/nodes/1/power_off",
            CommandKind::PowerOff,
            granite_core::Target::Node(1),
        ),
        (
            "/api/v1/nodes/2/clear_latch",
            CommandKind::ClearLatch,
            granite_core::Target::Node(2),
        ),
        (
            "/api/v1/nodes/plane0.unit0/unit_reset",
            CommandKind::UnitReset,
            granite_core::Target::Unit { plane: 0, unit: 0 },
        ),
        (
            "/api/v1/nodes/plane0/plane_reboot",
            CommandKind::PlaneReboot,
            granite_core::Target::Plane(0),
        ),
    ] {
        let r = rig.go(ApiRequest::new(Method::Post, path)
            .with_auth(Auth::Session(session.clone()))
            .with_body(b"{}"));
        assert_eq!(r.status, 200, "{path}: {}", body_text(&r));
        let cmd = rig.commands.seen.last().unwrap().clone();
        assert_eq!(cmd.action, action, "{path}");
        assert_eq!(cmd.target, target, "{path}");
        assert_eq!(body_json(&r)["result"], "accepted", "{path}");
        assert!(body_json(&r)["job"].is_number(), "{path}");
    }
}

// ---------------------------------------------------------------------
// The crash record (ADR 0007 component 3)
// ---------------------------------------------------------------------

#[test]
fn the_crash_record_is_served_acknowledged_and_cleared() {
    use granite_core::crash::{CrashRecord, CrashReason};

    let mut rig = Rig::new();
    let session = rig.setup();

    // No crash: the block is there and `last` is null, so a page never
    // has to tell "no record" from "old firmware".
    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/crash").with_auth(Auth::Session(session.clone())),
    );
    assert_eq!(r.status, 200);
    let v = body_json(&r);
    assert_eq!(v["count"], 0);
    assert_eq!(v["unacked"], 0);
    assert!(v["last"].is_null());

    // One panic with a dump.
    let mut record = CrashRecord::new(CrashReason::Panic);
    record.panic = Some(String::from("boom at src/main.rs:4:2 [dispatch]"));
    record.task = Some(String::from("dispatch"));
    record.pc = 0x4200_1234;
    record.image_sha = String::from("0123456789abcdef");
    record.fw = String::from("0.1.0-test");
    record.uptime_s = Some(3_600);
    record.boot_count = 9;
    record.dump = true;
    rig.platform.crash.record(record);

    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/crash").with_auth(Auth::Session(session.clone())),
    );
    let v = body_json(&r);
    assert_eq!(v["count"], 1);
    assert_eq!(v["unacked"], 1);
    assert_eq!(v["last"]["reason"], "panic");
    assert_eq!(v["last"]["task"], "dispatch");
    assert_eq!(v["last"]["uptime_s"], 3_600);
    assert_eq!(v["last"]["dump"], true);
    assert!(v["last"]["boot_unix"].is_null());

    // `status` carries the same block.
    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/status").with_auth(Auth::Session(session.clone())),
    );
    assert_eq!(body_json(&r)["crash"]["last"]["reason"], "panic");

    // The acknowledgement clears `unacked` and keeps the record.
    let r = rig.go(
        ApiRequest::new(Method::Post, "/api/v1/crash/ack")
            .with_auth(Auth::Session(session.clone()))
            .with_body(b"{}"),
    );
    assert_eq!(r.status, 200);
    let v = body_json(&r);
    assert_eq!(v["unacked"], 0);
    assert_eq!(v["count"], 1);
    assert_eq!(v["cleared"], false);
    assert_eq!(v["last"]["reason"], "panic");
    assert!(
        rig.platform.events.iter().any(|e| matches!(
            e,
            EventKind::Security { what, .. } if what == "crash_acked"
        )),
        "an acknowledgement is security-logged"
    );

    // A clear drops the record and the total.
    let r = rig.go(
        ApiRequest::new(Method::Post, "/api/v1/crash/ack")
            .with_auth(Auth::Session(session.clone()))
            .with_body(br#"{"clear":true}"#),
    );
    let v = body_json(&r);
    assert_eq!(v["count"], 0);
    assert_eq!(v["cleared"], true);
    assert!(v["last"].is_null());
    assert!(rig.platform.events.iter().any(|e| matches!(
        e,
        EventKind::Security { what, .. } if what == "crash_cleared"
    )));

    // Unauthenticated gets nothing, and GET is not an acknowledgement.
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/crash"));
    assert_eq!(r.status, 401);
    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/crash/ack").with_auth(Auth::Session(session)),
    );
    assert_eq!(r.status, 405);
}

// ---------------------------------------------------------------------
// Client-chosen API tokens
// ---------------------------------------------------------------------

/// A value a provisioning script would install on every controller of a
/// fleet: 47 characters out of the allowed alphabet.
const FLEET_TOKEN: &str = "granite-fleet-token-0123456789_abcdefghijklmnop";

#[test]
fn a_client_may_install_its_own_token_value() {
    let mut rig = Rig::new();
    let session = rig.setup();

    // POST with a value stores it and never echoes it back.
    let r = rig.go(
        ApiRequest::new(Method::Post, "/api/v1/security/tokens")
            .with_auth(Auth::Session(session.clone()))
            .with_body(format!(r#"{{"name":"fleet","token":"{FLEET_TOKEN}"}}"#).as_bytes()),
    );
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    assert_eq!(v["ok"], true);
    assert_eq!(v["name"], "fleet");
    assert!(v["token"].is_null(), "the value is the client's already");
    assert!(!body_text(&r).contains(FLEET_TOKEN));
    assert_eq!(
        rig.platform.security_events(),
        vec!["password_set", "login", "token_installed"]
    );
    assert!(
        rig.platform.events.iter().all(|e| !matches!(
            e,
            EventKind::Security { detail: Some(d), .. } if d.contains(FLEET_TOKEN)
        )),
        "the value is never logged"
    );
    assert!(
        rig.store
            .secrets
            .api_tokens
            .iter()
            .all(|t| t.hash != FLEET_TOKEN),
        "stored hashed, like a generated one"
    );

    // And it authenticates.
    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/state")
            .with_auth(Auth::Bearer(String::from(FLEET_TOKEN))),
    );
    assert_eq!(r.status, 200);

    // The name is still taken.
    let r = rig.go(
        ApiRequest::new(Method::Post, "/api/v1/security/tokens")
            .with_auth(Auth::Session(session.clone()))
            .with_body(format!(r#"{{"name":"fleet","token":"{FLEET_TOKEN}"}}"#).as_bytes()),
    );
    assert_eq!(r.status, 409, "{}", body_text(&r));
    let r = rig.go(
        ApiRequest::new(Method::Post, "/api/v1/security/tokens")
            .with_auth(Auth::Session(session))
            .with_body(br#"{"name":"fleet"}"#),
    );
    assert_eq!(r.status, 409, "a duplicate name is 409 either way");
}

#[test]
fn a_bad_token_value_is_refused() {
    let mut rig = Rig::new();
    let session = rig.setup();

    for body in [
        r#"{"name":"fleet","token":"too-short"}"#,
        r#"{"name":"fleet","token":"has spaces in it and is long enough"}"#,
        r#"{"name":"fleet","token":"has:colons:and:is:long:enough:to:pass"}"#,
        r#"{"name":"fleet","token":""}"#,
    ] {
        let r = rig.go(
            ApiRequest::new(Method::Post, "/api/v1/security/tokens")
                .with_auth(Auth::Session(session.clone()))
                .with_body(body.as_bytes()),
        );
        assert_eq!(r.status, 400, "{body}");
        assert!(body_json(&r)["error"].as_str().unwrap().contains("token"));
    }
    // Over the cap.
    let long = "a".repeat(api::CLIENT_TOKEN_MAX + 1);
    let r = rig.go(
        ApiRequest::new(Method::Post, "/api/v1/security/tokens")
            .with_auth(Auth::Session(session.clone()))
            .with_body(format!(r#"{{"name":"fleet","token":"{long}"}}"#).as_bytes()),
    );
    assert_eq!(r.status, 400);
    assert!(rig.store.secrets.api_tokens.is_empty(), "nothing stored");

    // Exactly the floor passes.
    let least = "b".repeat(api::CLIENT_TOKEN_MIN);
    let r = rig.go(
        ApiRequest::new(Method::Post, "/api/v1/security/tokens")
            .with_auth(Auth::Session(session))
            .with_body(format!(r#"{{"name":"fleet","token":"{least}"}}"#).as_bytes()),
    );
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert_eq!(rig.store.secrets.api_tokens.len(), 1);
}

#[test]
fn putting_a_token_creates_it_and_replacing_it_invalidates_the_old_value() {
    let mut rig = Rig::new();
    let session = rig.setup();

    // PUT on a name nobody used: created.
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/tokens/fleet")
            .with_auth(Auth::Session(session.clone()))
            .with_body(format!(r#"{{"token":"{FLEET_TOKEN}"}}"#).as_bytes()),
    );
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    assert_eq!(v["name"], "fleet");
    assert_eq!(v["replaced"], false);
    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/state")
            .with_auth(Auth::Bearer(String::from(FLEET_TOKEN))),
    );
    assert_eq!(r.status, 200);

    // PUT again with another value: rotation, one token under that name.
    let next = String::from(FLEET_TOKEN) + "-rotated";
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/tokens/fleet")
            .with_auth(Auth::Session(session.clone()))
            .with_body(format!(r#"{{"token":"{next}"}}"#).as_bytes()),
    );
    assert_eq!(r.status, 200, "{}", body_text(&r));
    assert_eq!(body_json(&r)["replaced"], true);
    assert_eq!(rig.store.secrets.api_tokens.len(), 1);
    assert_eq!(
        rig.platform.security_events(),
        vec!["password_set", "login", "token_installed", "token_replaced"]
    );

    let r = rig
        .go(ApiRequest::new(Method::Get, "/api/v1/state").with_auth(Auth::Bearer(next.clone())));
    assert_eq!(r.status, 200, "the new value works");
    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/state")
            .with_auth(Auth::Bearer(String::from(FLEET_TOKEN))),
    );
    assert_eq!(r.status, 401, "the old one does not");

    // A bad value changes nothing.
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/tokens/fleet")
            .with_auth(Auth::Session(session.clone()))
            .with_body(br#"{"token":"nope"}"#),
    );
    assert_eq!(r.status, 400);
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/state").with_auth(Auth::Bearer(next)));
    assert_eq!(r.status, 200, "still the value from before the refusal");

    // Unauthenticated, and a method the route does not have.
    let r = rig.go(
        ApiRequest::new(Method::Put, "/api/v1/security/tokens/fleet")
            .with_body(format!(r#"{{"token":"{FLEET_TOKEN}"}}"#).as_bytes()),
    );
    assert_eq!(r.status, 401);
    let r = rig.go(
        ApiRequest::new(Method::Post, "/api/v1/security/tokens/fleet")
            .with_auth(Auth::Session(session))
            .with_body(format!(r#"{{"token":"{FLEET_TOKEN}"}}"#).as_bytes()),
    );
    assert_eq!(r.status, 405);
}

// ---------------------------------------------------------------------
// The switch read routes (ADR 0006 component 23)
// ---------------------------------------------------------------------

/// A switch summary built the way the state payload carries it. Written
/// through the deserialiser so a field added to `SwitchObs` later does
/// not break this test.
fn switch_obs(reachable: bool, port: u8, node: u8, mac: &str) -> granite_core::switch::SwitchObs {
    serde_json::from_value(serde_json::json!({
        "reachable": reachable,
        "fw": "V200.1.8",
        "mac": "1C:2A:A3:24:26:7E",
        "managed": true,
        "ports": [{
            "port": port,
            "enabled": true,
            "link": true,
            "speed": "2.5G",
            "vlan_mode": "access",
            "vlan": 100,
            "node": node,
            "macs": [mac],
        }],
    }))
    .expect("a switch summary")
}

#[test]
fn the_switch_routes_report_the_ports_and_the_learned_macs() {
    let mut rig = Rig::new();
    let session = rig.setup();

    // No switch configured: both routes answer, with nothing in them.
    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/switch/ports")
            .with_auth(Auth::Session(session.clone())),
    );
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    assert_eq!(v["ok"], true);
    assert!(v["switches"].as_array().unwrap().is_empty());
    assert!(v["ports"].as_array().unwrap().is_empty());
    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/switch/hosts")
            .with_auth(Auth::Session(session.clone())),
    );
    assert_eq!(r.status, 200);
    assert!(body_json(&r)["hosts"].as_array().unwrap().is_empty());

    // Two switches, one of them away.
    rig.observed.switch = Some(switch_obs(true, 1, 1, "3C:EC:EF:01:02:03"));
    rig.observed.switch2 = Some(switch_obs(false, 2, 9, "3C:EC:EF:04:05:06"));

    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/switch/ports")
            .with_auth(Auth::Session(session.clone())),
    );
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    assert_eq!(
        v["switches"][0],
        serde_json::json!({"switch": 1, "reachable": true})
    );
    assert_eq!(
        v["switches"][1],
        serde_json::json!({"switch": 2, "reachable": false})
    );
    let ports = v["ports"].as_array().unwrap();
    assert_eq!(ports.len(), 2);
    assert_eq!(ports[0]["switch"], 1);
    assert_eq!(ports[0]["port"], 1);
    assert_eq!(ports[0]["enabled"], true);
    assert_eq!(ports[0]["link"], true);
    assert_eq!(ports[0]["speed"], "2.5G");
    assert_eq!(ports[0]["vlan_mode"], "access");
    assert_eq!(ports[0]["vlan"], 100);
    assert_eq!(ports[0]["node"], 1);
    assert_eq!(ports[1]["switch"], 2);
    assert_eq!(ports[1]["node"], 9);
    assert!(
        ports[0].get("macs").is_none(),
        "the MACs are the hosts route's"
    );

    let r = rig.go(
        ApiRequest::new(Method::Get, "/api/v1/switch/hosts")
            .with_auth(Auth::Session(session.clone())),
    );
    assert_eq!(r.status, 200);
    let hosts = body_json(&r)["hosts"].as_array().unwrap().clone();
    assert_eq!(hosts.len(), 2, "one entry per learned MAC");
    assert_eq!(
        hosts[0],
        serde_json::json!({"switch":1,"port":1,"mac":"3C:EC:EF:01:02:03","vlan":100,"node":1})
    );
    assert_eq!(hosts[1]["switch"], 2);
    assert_eq!(hosts[1]["mac"], "3C:EC:EF:04:05:06");

    // Authenticated like the rest, and read-only.
    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/switch/ports"));
    assert_eq!(r.status, 401);
    let r = rig.go(
        ApiRequest::new(Method::Post, "/api/v1/switch/hosts").with_auth(Auth::Session(session)),
    );
    assert_eq!(r.status, 405);
}

#[test]
fn a_submitted_verb_can_be_polled_by_its_id() {
    let mut rig = Rig::new();
    let session = rig.setup();
    let r = rig.go(ApiRequest::new(Method::Post, "/api/v1/nodes/1/on")
        .with_auth(Auth::Session(session.clone()))
        .with_body(b"{}"));
    assert_eq!(body_json(&r)["result"], "accepted", "{}", body_text(&r));
    let id = body_json(&r)["id"].as_str().unwrap().to_string();
    let job = body_json(&r)["job"].clone();

    // The transport copies the log into the snapshot every tick.
    rig.commands.jobs.apply(&mut rig.observed);
    let r = rig.go(ApiRequest::new(Method::Get, format!("/api/v1/jobs/{id}"))
        .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 200, "{}", body_text(&r));
    let v = body_json(&r);
    assert_eq!(v["id"], id.as_str());
    assert_eq!(v["state"], "pending");
    assert_eq!(v["verb"], "on");
    assert_eq!(v["job"], job);

    let r = rig.go(ApiRequest::new(Method::Get, "/api/v1/jobs/api-999")
        .with_auth(Auth::Session(session.clone())));
    assert_eq!(r.status, 404);
    let r = rig.go(ApiRequest::new(Method::Get, format!("/api/v1/jobs/{id}")));
    assert_eq!(r.status, 401);
}
