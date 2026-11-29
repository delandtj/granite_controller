//! The crash record of ADR 0007 end to end on the host: a scenario
//! injects the record the board would have found at boot, and the HTTP
//! API, the retained-topic payload, the acknowledgement and the Modbus
//! registers are all checked against it.
//!
//! What is real here: `granite_core::crash`, the route table, the
//! register map and the fault word. What is faked: the crash itself -
//! there is no RTC memory and no coredump partition on the host, so the
//! `[crash]` section of the scenario stands in for them.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use granite_core::crash::CrashReason;
use granite_core::modbus_map::{
    CRASH_COUNT_ADDR, CRASH_REASON_ADDR, CRASH_UNACKED_ADDR, FAULTS_ADDR, FwVersion, Image,
    RegKind, ResultCode, crash_faults, fault_bits,
};
use granite_sim::scenario::CrashScenario;
use granite_sim::{Scenario, Sim};

const PASSWORD: &str = "correct horse battery";

struct Server {
    base: String,
    client: reqwest::Client,
    cookie: Option<String>,
    sim: Arc<Mutex<Sim>>,
}

impl Server {
    async fn start(scenario: Scenario) -> Server {
        let mut scenario = scenario;
        scenario.normalise();
        let sim = Arc::new(Mutex::new(Sim::new(
            scenario,
            "-----BEGIN CERTIFICATE-----\ntest\n-----END CERTIFICATE-----\n",
            "-----BEGIN PRIVATE KEY-----\ntest\n-----END PRIVATE KEY-----\n",
        )));
        let app = granite_sim::http::app(sim.clone(), None);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .await
            .unwrap();
        });
        let mut server = Server {
            base: format!("http://{addr}"),
            client: reqwest::Client::new(),
            cookie: None,
            sim,
        };
        server
            .post(
                "/api/v1/security/password",
                serde_json::json!({"password": PASSWORD}),
            )
            .await;
        let (status, login) = server
            .post("/api/v1/session", serde_json::json!({"password": PASSWORD}))
            .await;
        assert_eq!(status, 200, "{login}");
        server
    }

    async fn call(
        &mut self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> (u16, serde_json::Value) {
        let mut req = self.client.request(method, format!("{}{path}", self.base));
        if let Some(cookie) = &self.cookie {
            req = req.header("cookie", cookie);
        }
        if let Some(body) = body {
            req = req.json(&body);
        }
        let response = req.send().await.unwrap();
        let status = response.status().as_u16();
        if let Some(set) = response.headers().get("set-cookie")
            && let Ok(value) = set.to_str()
        {
            let pair = value.split(';').next().unwrap_or("").to_string();
            self.cookie = (!pair.ends_with('=')).then_some(pair);
        }
        let text = response.text().await.unwrap();
        let value = serde_json::from_str(&text)
            .unwrap_or_else(|_| serde_json::Value::String(text.clone()));
        (status, value)
    }

    async fn get(&mut self, path: &str) -> (u16, serde_json::Value) {
        self.call(reqwest::Method::GET, path, None).await
    }

    async fn post(&mut self, path: &str, body: serde_json::Value) -> (u16, serde_json::Value) {
        self.call(reqwest::Method::POST, path, Some(body)).await
    }
}

/// A controller that panicked an hour into its last run, with a dump.
fn crashed() -> Scenario {
    Scenario {
        crash: CrashScenario {
            reason: Some(CrashReason::Panic),
            panic: Some(String::from(
                "called `Option::unwrap()` on a `None` value at src/switch/mod.rs:812:30 [switch]",
            )),
            task: Some(String::from("switch")),
            pc: 0x4200_1234,
            ra: 0x4200_5678,
            cause: 7,
            mtval: 4,
            image_sha: String::from("0123456789abcdef"),
            fw: String::from("0.0.9"),
            uptime_s: 3_600,
            boot_unix: 1_764_400_000,
            boot_count: 12,
            dump: true,
            count: 3,
            unacked: 2,
        },
        ..Scenario::default()
    }
}

/// The three registers and fault bit 10 for whatever the simulator's
/// record says right now: the same call the firmware's Modbus server
/// makes.
fn registers(sim: &Sim) -> (u16, u16, u16, u16) {
    use granite_core::api::Platform as _;

    let state = sim.platform.crash();
    let snapshot = sim.observed.clone();
    let image = Image::new(
        &snapshot,
        FwVersion::default(),
        crash_faults(&state),
        ResultCode::Idle,
    )
    .with_crash(state.regs());
    (
        image.word(RegKind::InputRegister, CRASH_UNACKED_ADDR).unwrap(),
        image.word(RegKind::InputRegister, CRASH_COUNT_ADDR).unwrap(),
        image.word(RegKind::InputRegister, CRASH_REASON_ADDR).unwrap(),
        image.word(RegKind::InputRegister, FAULTS_ADDR).unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn a_controller_that_crashed_reports_it_everywhere() {
    let mut s = Server::start(crashed()).await;

    // GET /api/v1/crash.
    let (status, crash) = s.get("/api/v1/crash").await;
    assert_eq!(status, 200, "{crash}");
    assert_eq!(crash["count"], 3);
    assert_eq!(crash["unacked"], 2);
    let last = &crash["last"];
    assert_eq!(last["reason"], "panic");
    assert!(
        last["panic"]
            .as_str()
            .unwrap()
            .contains("src/switch/mod.rs:812:30")
    );
    assert_eq!(last["task"], "switch");
    assert_eq!(last["pc"], 0x4200_1234u32);
    assert_eq!(last["image_sha"], "0123456789abcdef");
    // The version that crashed, which after an OTA is not the running
    // one.
    assert_eq!(last["fw"], "0.0.9");
    assert_eq!(last["uptime_s"], 3_600);
    assert_eq!(last["boot_unix"], 1_764_400_000u64);
    assert_eq!(last["boot_count"], 12);
    assert_eq!(last["dump"], true);

    // The same block inside status, which is what the page polls.
    let (status, st) = s.get("/api/v1/status").await;
    assert_eq!(status, 200);
    assert_eq!(st["crash"]["unacked"], 2);
    assert_eq!(st["crash"]["last"]["reason"], "panic");

    // The payload of the retained `<base>/crash` topic is the same JSON
    // the route serves (one builder, two transports).
    {
        use granite_core::api::Platform as _;

        let sim = s.sim.lock().unwrap();
        let topic = sim.platform.crash().to_json();
        let from_topic: serde_json::Value = serde_json::from_str(&topic).unwrap();
        assert_eq!(from_topic["last"], crash["last"]);
        assert_eq!(from_topic["count"], crash["count"]);
    }

    // The registers and fault bit 10.
    {
        let sim = s.sim.lock().unwrap();
        assert_eq!(registers(&sim), (2, 3, 1, fault_bits::CRASH_UNACKED));
    }

    // The boot said so in the log, so a console user sees it too.
    {
        let sim = s.sim.lock().unwrap();
        assert!(
            sim.platform
                .log
                .iter()
                .any(|line| line.contains("crash record: panic")),
            "the boot logs the record"
        );
    }

    // Acknowledge: the banner condition and bit 10 go, the history
    // stays.
    let (status, acked) = s.post("/api/v1/crash/ack", serde_json::json!({})).await;
    assert_eq!(status, 200, "{acked}");
    assert_eq!(acked["unacked"], 0);
    assert_eq!(acked["count"], 3);
    assert_eq!(acked["last"]["reason"], "panic");
    {
        let sim = s.sim.lock().unwrap();
        assert_eq!(registers(&sim), (0, 3, 1, 0));
        assert_eq!(sim.platform.crash_published, 1, "the topic is republished");
    }

    // Clear: the counter and the record go.
    let (status, cleared) = s
        .post("/api/v1/crash/ack", serde_json::json!({"clear": true}))
        .await;
    assert_eq!(status, 200, "{cleared}");
    assert_eq!(cleared["count"], 0);
    assert!(cleared["last"].is_null());
    {
        let sim = s.sim.lock().unwrap();
        assert_eq!(registers(&sim), (0, 0, 0, 0));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_controller_that_never_crashed_says_so() {
    let mut s = Server::start(Scenario::default()).await;

    let (status, crash) = s.get("/api/v1/crash").await;
    assert_eq!(status, 200);
    assert_eq!(crash["count"], 0);
    assert_eq!(crash["unacked"], 0);
    assert!(crash["last"].is_null());

    let (_, st) = s.get("/api/v1/status").await;
    assert!(st["crash"]["last"].is_null());

    let sim = s.sim.lock().unwrap();
    assert_eq!(registers(&sim), (0, 0, 0, 0));
}

/// A brown-out tells "power" from "bug": a record, no dump, no panic
/// message, and no uptime when the RTC domain lost it.
#[tokio::test(flavor = "multi_thread")]
async fn a_brownout_is_a_record_without_a_dump() {
    let scenario = Scenario {
        crash: CrashScenario {
            reason: Some(CrashReason::BrownOut),
            ..CrashScenario::default()
        },
        ..Scenario::default()
    };
    let mut s = Server::start(scenario).await;

    let (_, crash) = s.get("/api/v1/crash").await;
    assert_eq!(crash["count"], 1);
    assert_eq!(crash["unacked"], 1);
    assert_eq!(crash["last"]["reason"], "brown_out");
    assert!(crash["last"]["panic"].is_null());
    assert!(crash["last"]["task"].is_null());
    assert!(crash["last"]["uptime_s"].is_null());
    assert_eq!(crash["last"]["dump"], false);

    let sim = s.sim.lock().unwrap();
    assert_eq!(registers(&sim), (1, 1, 4, fault_bits::CRASH_UNACKED));
}
