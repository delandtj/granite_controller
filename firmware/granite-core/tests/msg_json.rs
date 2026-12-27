//! JSON fixtures for every command and every event, in both directions.
//! These are the wire contract; changing one means changing clients.

use granite_core::Target;
use granite_core::config::{NodesCfg, Section, SwitchId};
use granite_core::hal::{BootReason, Switch};
use granite_core::jobs::{JobLog, SubmittedJob};
use granite_core::msg::{
    Args, Code, Command, CommandKind, Event, EventKind, LWT_PAYLOAD, Outcome, PROTOCOL_VERSION,
    Reply, State, Status, Topics, event_from_client, event_from_rule, switch_event, sys_event,
};
use granite_core::node::NodeSettings;
use granite_core::observed::{NodeObs, Observed, PlaneObs, ProbeObs, Stamped, UnitObs};
use granite_core::plane::event::ClientEvent;
use granite_core::plane::model::{HostState, PowerState};
use granite_core::plane::{Command as PlaneJob, FinishedJob, JobOutcome, NodeCommand, Plane};
use granite_core::rules::{Fired, Rearm, RuleAction};
use serde_json::{Value, json};

fn roundtrip_command(cmd: &Command, fixture: Value) {
    let encoded: Value = serde_json::from_str(&cmd.to_json().unwrap()).unwrap();
    assert_eq!(encoded, fixture, "serialising {cmd:?}");
    let decoded = Command::from_json(&fixture.to_string()).unwrap();
    assert_eq!(&decoded, cmd, "parsing {fixture}");
}

fn roundtrip_event(ev: &Event, fixture: Value) {
    let encoded: Value = serde_json::from_str(&ev.to_json().unwrap()).unwrap();
    assert_eq!(encoded, fixture, "serialising {ev:?}");
    let decoded: Event = serde_json::from_value(fixture.clone()).unwrap();
    assert_eq!(&decoded, ev, "parsing {fixture}");
}

#[test]
fn command_fixtures() {
    roundtrip_command(
        &Command::new("c-1", CommandKind::On).with_target(Target::Node(3)),
        json!({"v":1,"id":"c-1","action":"on","target":3}),
    );
    roundtrip_command(
        &Command::new("c-2", CommandKind::Off)
            .with_target(Target::Node(3))
            .with_args(Args {
                no_escalate: true,
                ..Args::default()
            }),
        json!({"v":1,"id":"c-2","action":"off","target":3,"args":{"no_escalate":true}}),
    );
    roundtrip_command(
        &Command::new("c-3", CommandKind::ForceOff).with_target(Target::Node(8)),
        json!({"v":1,"id":"c-3","action":"force_off","target":8}),
    );
    roundtrip_command(
        &Command::new("c-3b", CommandKind::ForceButtonOff).with_target(Target::Node(8)),
        json!({"v":1,"id":"c-3b","action":"force_button_off","target":8}),
    );
    roundtrip_command(
        &Command::new("c-3c", CommandKind::ForcePowerOff).with_target(Target::Node(8)),
        json!({"v":1,"id":"c-3c","action":"force_power_off","target":8}),
    );
    roundtrip_command(
        &Command::new("c-4", CommandKind::Reset)
            .with_target(Target::Node(1))
            .with_args(Args {
                force: true,
                ..Args::default()
            }),
        json!({"v":1,"id":"c-4","action":"reset","target":1,"args":{"force":true}}),
    );
    roundtrip_command(
        &Command::new("c-5", CommandKind::Cycle)
            .with_target(Target::Node(2))
            .with_args(Args {
                hard: true,
                ..Args::default()
            }),
        json!({"v":1,"id":"c-5","action":"cycle","target":2,"args":{"hard":true}}),
    );
    roundtrip_command(
        &Command::new("c-6", CommandKind::Press)
            .with_target(Target::Node(5))
            .with_args(Args {
                switch: Some(granite_core::msg::SwitchArg::Side(Switch::Rst)),
                duration_ms: Some(1_500),
                ..Args::default()
            }),
        json!({"v":1,"id":"c-6","action":"press","target":5,
               "args":{"switch":"rst","duration_ms":1500}}),
    );
    roundtrip_command(
        &Command::new("c-7", CommandKind::OnAll),
        json!({"v":1,"id":"c-7","action":"on_all","target":"all"}),
    );
    roundtrip_command(
        &Command::new("c-8", CommandKind::RuleAck).with_args(Args {
            rule: Some(2),
            ..Args::default()
        }),
        json!({"v":1,"id":"c-8","action":"rule_ack","target":"all","args":{"rule":2}}),
    );
    roundtrip_command(
        &Command::new("c-9", CommandKind::ProbeScan),
        json!({"v":1,"id":"c-9","action":"probe_scan","target":"all"}),
    );
    roundtrip_command(
        &Command::new("c-10", CommandKind::ConfigGet).with_args(Args {
            section: Some(Section::Net),
            ..Args::default()
        }),
        json!({"v":1,"id":"c-10","action":"config_get","target":"all","args":{"section":"net"}}),
    );
    roundtrip_command(
        &Command::new("c-11", CommandKind::ConfigSet).with_args(Args {
            section: Some(Section::Sys),
            config: Some(json!({"log_level":"info"})),
            ..Args::default()
        }),
        json!({"v":1,"id":"c-11","action":"config_set","target":"all",
               "args":{"section":"sys","config":{"log_level":"info"}}}),
    );
    roundtrip_command(
        &Command::new("c-12", CommandKind::Ota).with_args(Args {
            url: Some("https://fw.example/granite-0.2.0.bin".into()),
            sha256: Some("a".repeat(64)),
            ..Args::default()
        }),
        json!({"v":1,"id":"c-12","action":"ota","target":"all",
               "args":{"url":"https://fw.example/granite-0.2.0.bin","sha256":"a".repeat(64)}}),
    );
    roundtrip_command(
        &Command::new("c-13", CommandKind::Reboot),
        json!({"v":1,"id":"c-13","action":"reboot","target":"all"}),
    );
    roundtrip_command(
        &Command::new("c-14", CommandKind::FactoryReset).with_args(Args {
            confirm: Some("granite-aabbcc".into()),
            ..Args::default()
        }),
        json!({"v":1,"id":"c-14","action":"factory_reset","target":"all",
               "args":{"confirm":"granite-aabbcc"}}),
    );
}

#[test]
fn every_command_kind_has_a_fixture() {
    // Keeps the fixture list above honest when a kind is added.
    let kinds = [
        CommandKind::On,
        CommandKind::Off,
        CommandKind::ForceOff,
        CommandKind::ForceButtonOff,
        CommandKind::ForcePowerOff,
        CommandKind::Reset,
        CommandKind::Cycle,
        CommandKind::Press,
        CommandKind::OnAll,
        CommandKind::PowerOn,
        CommandKind::PowerOff,
        CommandKind::ClearLatch,
        CommandKind::UnitReset,
        CommandKind::PlaneReboot,
        CommandKind::RuleAck,
        CommandKind::ProbeScan,
        CommandKind::ConfigGet,
        CommandKind::ConfigSet,
        CommandKind::Ota,
        CommandKind::Reboot,
        CommandKind::FactoryReset,
    ];
    assert_eq!(kinds.len(), 21);
    for k in kinds {
        let json = serde_json::to_string(&k).unwrap();
        assert_eq!(json, format!("\"{}\"", k.as_str()));
        let back: CommandKind = serde_json::from_str(&json).unwrap();
        assert_eq!(back, k);
        assert_eq!(CommandKind::from_str_opt(k.as_str()), Some(k));
    }
    // The verbs that become plane jobs (ADR 0004 decision 4, plus the
    // two explicit force verbs).
    assert_eq!(CommandKind::PLANE_VERBS.len(), 14);
    assert!(CommandKind::ForceButtonOff.is_node_verb());
    assert!(CommandKind::ForcePowerOff.is_node_verb());
    assert!(CommandKind::On.is_plane_verb() && CommandKind::On.is_node_verb());
    assert!(CommandKind::UnitReset.is_plane_verb());
    assert!(!CommandKind::UnitReset.is_node_verb());
    assert!(!CommandKind::Reboot.is_plane_verb());
    assert_eq!(CommandKind::from_str_opt("nonsense"), None);
}

#[test]
fn the_new_targets_round_trip() {
    for (text, target) in [
        ("all", Target::All),
        ("plane2", Target::Plane(2)),
        ("plane2.unit3", Target::Unit { plane: 2, unit: 3 }),
    ] {
        let cmd = Command::new("c-t", CommandKind::On).with_target(target);
        let v: Value = serde_json::from_str(&cmd.to_json().unwrap()).unwrap();
        assert_eq!(v["target"], json!(text));
        assert_eq!(Command::from_json(&v.to_string()).unwrap().target, target);
    }
    let node = Command::new("c-t", CommandKind::On).with_target(Target::Node(40));
    let v: Value = serde_json::from_str(&node.to_json().unwrap()).unwrap();
    assert_eq!(v["target"], json!(40), "a node id stays a number");
}

#[test]
fn a_command_with_a_signature_keeps_it() {
    let json = r#"{"v":1,"id":"c-1","action":"on","target":3,"sig":"MEUCIQ.."}"#;
    let cmd = Command::from_json(json).unwrap();
    assert_eq!(cmd.sig.as_deref(), Some("MEUCIQ.."));
    assert!(cmd.to_json().unwrap().contains("\"sig\":\"MEUCIQ..\""));
}

#[test]
fn a_command_without_v_defaults_to_the_current_version() {
    let cmd = Command::from_json(r#"{"id":"c","action":"reboot"}"#).unwrap();
    assert_eq!(cmd.v, PROTOCOL_VERSION);
    assert_eq!(cmd.target, Target::All);
    assert!(cmd.args.is_empty());
}

#[test]
fn a_bad_target_is_rejected_at_parse_time() {
    assert!(Command::from_json(r#"{"id":"c","action":"on","target":65}"#).is_err());
    assert!(Command::from_json(r#"{"id":"c","action":"on","target":0}"#).is_err());
    assert!(Command::from_json(r#"{"id":"c","action":"on","target":"plane8"}"#).is_err());
    assert!(Command::from_json(r#"{"id":"c","action":"on","target":"both"}"#).is_err());
    // The ADR's two spellings both work, and "3" as a string too.
    assert_eq!(
        Command::from_json(r#"{"id":"c","action":"on","target":"all"}"#)
            .unwrap()
            .target,
        Target::All
    );
    assert_eq!(
        Command::from_json(r#"{"id":"c","action":"on","target":"3"}"#)
            .unwrap()
            .target,
        Target::Node(3)
    );
}

#[test]
fn an_unknown_action_is_rejected() {
    assert!(Command::from_json(r#"{"id":"c","action":"self_destruct"}"#).is_err());
}

#[test]
fn reply_fixtures() {
    let accepted = Reply::accepted("c-1");
    assert_eq!(
        serde_json::from_str::<Value>(&accepted.to_json().unwrap()).unwrap(),
        json!({"v":1,"id":"c-1","ok":true,"outcome":"accepted",
               "result":"accepted","error":null})
    );

    let queued = Reply::accepted("c-9").with_job(12);
    assert_eq!(
        serde_json::from_str::<Value>(&queued.to_json().unwrap()).unwrap(),
        json!({"v":1,"id":"c-9","ok":true,"outcome":"accepted",
               "result":"accepted","error":null,"job":12})
    );

    let failed = Reply::of_outcome("c-2", JobOutcome::Failed, Some(Code::NotPresent));
    assert_eq!(
        serde_json::from_str::<Value>(&failed.to_json().unwrap()).unwrap(),
        json!({"v":1,"id":"c-2","ok":false,"outcome":"failed",
               "code":"not_present","result":null,
               "error":"failed: not_present"})
    );
    let absent = Reply::of_outcome("c-3", JobOutcome::Absent, None);
    assert_eq!(absent.error.as_deref(), Some("absent"));
    let done = Reply::of_outcome("c-4", JobOutcome::Done, None);
    assert_eq!(done.result.as_deref(), Some("done"));

    let data = Reply::ok("c-3", "ok").with_data(json!({"log_level":"warn"}));
    assert_eq!(
        serde_json::from_str::<Value>(&data.to_json().unwrap()).unwrap(),
        json!({"v":1,"id":"c-3","ok":true,"outcome":"done","result":"ok",
               "error":null,"data":{"log_level":"warn"}})
    );
}

#[test]
fn event_fixtures() {
    roundtrip_event(
        &Event::new(
            1_000,
            EventKind::NodeState {
                node: 3,
                power: "on".into(),
                host: "sleep".into(),
            },
        ),
        json!({"v":1,"ts":1000,"kind":"node_state","node":3,"power":"on","host":"sleep"}),
    );
    roundtrip_event(
        &Event::new(
            1_100,
            EventKind::Accepted {
                id: "c-1".into(),
                action: CommandKind::OnAll,
                target: Target::All,
                job: 3,
                outcome: Outcome::Accepted,
            },
        ),
        json!({"v":1,"ts":1100,"kind":"accepted","id":"c-1","action":"on_all",
               "target":"all","job":3,"outcome":"accepted"}),
    );
    roundtrip_event(
        &Event::new(
            1_200,
            EventKind::ActionDone {
                id: "c-1".into(),
                node: Some(3),
                action: CommandKind::On,
                result: "done".into(),
                outcome: Outcome::Done,
                code: None,
                latch: None,
                hard_cut: false,
                rail_cut: false,
            },
        ),
        json!({"v":1,"ts":1200,"kind":"action_done","id":"c-1","node":3,
               "action":"on","result":"done","outcome":"done"}),
    );
    // A `force_off` the controller had to cut the rail for (ADR 0004,
    // "`force_off` always ends with the rail down").
    roundtrip_event(
        &Event::new(
            1_220,
            EventKind::ActionDone {
                id: "c-9".into(),
                node: Some(7),
                action: CommandKind::ForceOff,
                result: "done".into(),
                outcome: Outcome::Done,
                code: None,
                latch: None,
                hard_cut: false,
                rail_cut: true,
            },
        ),
        json!({"v":1,"ts":1220,"kind":"action_done","id":"c-9","node":7,
               "action":"force_off","result":"done","outcome":"done",
               "rail_cut":true}),
    );
    // A node with no front panel: the rail went down with no shutdown,
    // and the event says so (ADR 0004, "Nodes without a front panel").
    roundtrip_event(
        &Event::new(
            1_250,
            EventKind::ActionDone {
                id: "c-3".into(),
                node: Some(5),
                action: CommandKind::Off,
                result: granite_core::plane::HARD_CUT_TEXT.into(),
                outcome: Outcome::Done,
                code: Some(Code::HardCut),
                latch: None,
                hard_cut: true,
                rail_cut: false,
            },
        ),
        json!({"v":1,"ts":1250,"kind":"action_done","id":"c-3","node":5,
               "action":"off","result":"rail cut, no shutdown",
               "outcome":"done","code":"hard_cut","hard_cut":true}),
    );
    roundtrip_event(
        &Event::new(
            1_300,
            EventKind::ActionFailed {
                id: "c-2".into(),
                node: Some(4),
                action: CommandKind::ForceOff,
                error: "failed: failed".into(),
                outcome: Outcome::Failed,
                code: Some(Code::Failed),
                latch: None,
                hard_cut: false,
                rail_cut: false,
            },
        ),
        json!({"v":1,"ts":1300,"kind":"action_failed","id":"c-2","node":4,
               "action":"force_off","error":"failed: failed",
               "outcome":"failed","code":"failed"}),
    );
    // A force_off whose sequence failed and whose rail the controller
    // cut anyway: the flag travels on the failed event too, so the ack
    // the transports build from it keeps it (ADR 0004, "`force_off`
    // always ends with the rail down").
    roundtrip_event(
        &Event::new(
            1_350,
            EventKind::ActionFailed {
                id: "c-3".into(),
                node: Some(9),
                action: CommandKind::ForceOff,
                error: "failed: failed".into(),
                outcome: Outcome::Failed,
                code: Some(Code::Failed),
                latch: None,
                hard_cut: false,
                rail_cut: true,
            },
        ),
        json!({"v":1,"ts":1350,"kind":"action_failed","id":"c-3","node":9,
               "action":"force_off","error":"failed: failed",
               "outcome":"failed","code":"failed","rail_cut":true}),
    );
    roundtrip_event(
        &Event::new(
            1_400,
            EventKind::Plane {
                what: "plane_lost".into(),
                address: Some(0x31),
                node: None,
                unit: None,
                detail: None,
            },
        ),
        json!({"v":1,"ts":1400,"kind":"plane","what":"plane_lost","address":49}),
    );
    roundtrip_event(
        &Event::new(
            1_500,
            EventKind::RuleFired {
                rule: 1,
                name: "probe over temperature".into(),
                action: "force_off".into(),
                target: Target::All,
                value: Some(7_123),
                needs_ack: false,
            },
        ),
        json!({"v":1,"ts":1500,"kind":"rule_fired","rule":1,
               "name":"probe over temperature","action":"force_off","target":"all",
               "value":7123,"needs_ack":false}),
    );
    roundtrip_event(
        &Event::new(
            1_600,
            EventKind::Fault {
                fault: "press_deadline".into(),
                node: Some(2),
                id: Some("c-4".into()),
            },
        ),
        json!({"v":1,"ts":1600,"kind":"fault","fault":"press_deadline",
               "node":2,"id":"c-4"}),
    );
    roundtrip_event(
        &Event::new(
            1_700,
            EventKind::Ota {
                phase: "downloading".into(),
                progress: Some(42),
                detail: None,
            },
        ),
        json!({"v":1,"ts":1700,"kind":"ota","phase":"downloading",
               "progress":42,"detail":null}),
    );
    roundtrip_event(
        &Event::new(
            1_800,
            EventKind::Config {
                section: Some(Section::Nodes),
                change: "fallback".into(),
                detail: Some("parse error".into()),
            },
        ),
        json!({"v":1,"ts":1800,"kind":"config","section":"nodes",
               "change":"fallback","detail":"parse error"}),
    );
}

#[test]
fn plane_client_events_become_published_events() {
    let found = ClientEvent::PlaneFound {
        address: 0x30,
        firmware: granite_proto::Version::new(0, 2, 1),
        boot_count: 4,
    };
    let ev = event_from_client(&found, 900).expect("a published event");
    assert_eq!(
        serde_json::from_str::<Value>(&ev.to_json().unwrap()).unwrap(),
        json!({"v":1,"ts":900,"kind":"plane","what":"plane_found","address":48,
               "detail":"firmware 0.2.1, boot 4"})
    );

    let slot = ClientEvent::Node {
        node: 3,
        address: 0x30,
        slot: 2,
        kind: granite_proto::EventKind::Tripped,
        uptime_s: 12,
    };
    let ev = event_from_client(&slot, 1).expect("a published event");
    assert_eq!(
        serde_json::from_str::<Value>(&ev.to_json().unwrap()).unwrap(),
        json!({"v":1,"ts":1,"kind":"plane","what":"tripped","address":48,
               "node":3,"detail":"tripped"})
    );

    let unit = ClientEvent::Unit {
        address: 0x31,
        unit: 2,
        kind: granite_proto::EventKind::UnitHotSwapLatchedOff,
        uptime_s: 12,
    };
    let ev = event_from_client(&unit, 2).expect("a published event");
    let v: Value = serde_json::from_str(&ev.to_json().unwrap()).unwrap();
    assert_eq!(v["unit"], json!(2));
    assert_eq!(v["what"], json!("unit_hot_swap_latched_off"));

    // A finished job is answered by the ack and by action_done, not by a
    // plane event.
    assert!(
        event_from_client(
            &ClientEvent::JobFinished {
                id: 1,
                outcome: JobOutcome::Done,
                code: None,
            },
            1
        )
        .is_none()
    );
}

#[test]
fn a_finished_job_becomes_an_ack_and_an_event() {
    let mut log = JobLog::new();
    log.note(
        "c-7",
        CommandKind::ForceOff,
        Target::Node(2),
        &[SubmittedJob::new(5, vec![2])],
        100,
    );
    let finished = FinishedJob {
        id: 5,
        command: PlaneJob::Node(NodeCommand::force_off(2)),
        outcome: JobOutcome::Done,
        code: Some(granite_proto::ResultCode::Ok),
        submitted_ms: 100,
        finished_ms: 900,
        rail_cut: false,
        latched: None,
        no_host_light: false,
        already_off: false,
    };
    let done = log.finish(&finished, 900);
    let reply = done.reply.expect("the command is finished");
    let event = done.event.expect("and it has an event");
    assert_eq!(
        serde_json::from_str::<Value>(&reply.to_json().unwrap()).unwrap(),
        json!({"v":1,"id":"c-7","ok":true,"outcome":"done","result":"done",
               "error":null,"job":5})
    );
    assert_eq!(
        serde_json::from_str::<Value>(&Event::new(900, event).to_json().unwrap()).unwrap(),
        json!({"v":1,"ts":900,"kind":"action_done","id":"c-7","node":2,
               "action":"force_off","result":"done","outcome":"done"})
    );
}

#[test]
fn fired_rules_become_published_events() {
    let fired = Fired {
        rule_id: 2,
        name: "leak float closed".into(),
        action: RuleAction::Act {
            kind: CommandKind::ForceOff,
        },
        target: Target::All,
        value: Some(1),
        rearm: Rearm::Manual,
        retry: false,
    };
    let ev = event_from_rule(&fired, 2_000);
    assert_eq!(
        serde_json::from_str::<Value>(&ev.to_json().unwrap()).unwrap(),
        json!({"v":1,"ts":2000,"kind":"rule_fired","rule":2,
               "name":"leak float closed","action":"force_off","target":"all",
               "value":1,"needs_ack":true})
    );
}

#[test]
fn status_and_lwt_fixtures() {
    let s = Status::online("0.1.0", "192.168.1.5", 4_242, BootReason::PowerOn);
    assert_eq!(
        serde_json::from_str::<Value>(&s.to_json().unwrap()).unwrap(),
        json!({"v":1,"online":true,"fw":"0.1.0","ip":"192.168.1.5",
               "uptime_s":4242,"boot_reason":"power_on"})
    );
    assert_eq!(
        serde_json::from_str::<Value>(LWT_PAYLOAD).unwrap(),
        json!({"v":1,"online":false})
    );
}

/// ADR 0009 component 4: the retained `status` payload carries this
/// run's boot id, and a payload without one is what it always was.
#[test]
fn status_carries_the_boot_id() {
    let s = Status::online("0.1.0", "192.168.1.5", 4_242, BootReason::PowerOn)
        .with_boot("7f3a91c2");
    assert_eq!(
        serde_json::from_str::<Value>(&s.to_json().unwrap()).unwrap(),
        json!({"v":1,"online":true,"fw":"0.1.0","ip":"192.168.1.5",
               "uptime_s":4242,"boot_reason":"power_on","boot":"7f3a91c2"})
    );
    // A build with no boot id leaves the field out rather than
    // publishing an empty string.
    let none = Status::online("0.1.0", "", 1, BootReason::PowerOn).with_boot("");
    assert_eq!(none.boot, None);
    let old = json!({"v":1,"online":true,"fw":"0.1.0","ip":"","uptime_s":1,
                     "boot_reason":"power_on"});
    let parsed: Status = serde_json::from_value(old).unwrap();
    assert_eq!(parsed.boot, None);
}

#[test]
fn status_carries_the_heap_figures() {
    // ADR 0001 component 27: additive, so a payload without them is
    // what it always was (the fixture above), and one with them adds a
    // `heap` object of three byte counts.
    let s = Status::online("0.1.0", "192.168.1.5", 4_242, BootReason::PowerOn)
        .with_heap(138_240, 61_440, 73_728);
    assert_eq!(
        serde_json::from_str::<Value>(&s.to_json().unwrap()).unwrap(),
        json!({"v":1,"online":true,"fw":"0.1.0","ip":"192.168.1.5",
               "uptime_s":4242,"boot_reason":"power_on",
               "heap":{"free":138240,"low":61440,"largest":73728}})
    );
    // And a consumer's payload without the field still parses.
    let old = json!({"v":1,"online":true,"fw":"0.1.0","ip":"","uptime_s":1,
                     "boot_reason":"power_on"});
    let parsed: Status = serde_json::from_value(old).unwrap();
    assert_eq!(parsed.heap, None);
}

#[test]
fn sys_event_fixtures() {
    // ADR 0001 component 27: the low-heap pair and the coredump report.
    roundtrip_event(
        &sys_event(1_000, "heap_low", Some(String::from("free 30000 bytes"))),
        json!({"v":1,"ts":1000,"kind":"sys","what":"heap_low",
               "detail":"free 30000 bytes"}),
    );
    roundtrip_event(
        &sys_event(2_000, "heap_ok", None),
        json!({"v":1,"ts":2000,"kind":"sys","what":"heap_ok"}),
    );
    roundtrip_event(
        &sys_event(
            3_000,
            "coredump",
            Some(String::from(
                "task switch, pc 0x42009a1c, ra 0x42009a04, cause 7, image 1a2b3c4d5e6f7a8b",
            )),
        ),
        json!({"v":1,"ts":3000,"kind":"sys","what":"coredump",
               "detail":"task switch, pc 0x42009a1c, ra 0x42009a04, cause 7, \
                         image 1a2b3c4d5e6f7a8b"}),
    );
}

#[test]
fn state_payload_shape() {
    let mut o = Observed::new();
    let mut plane = PlaneObs::of_plane(&Plane::new(0x30));
    plane.plane_type = "pp48_chained".into();
    plane.firmware = "0.2.1".into();
    plane.bus_volts = 1_204;
    plane.core_temperature = Some(352);
    plane.boot_count = 3;
    plane.uptime_s = 77;
    plane.image_state = "confirmed".into();
    plane.units = vec![UnitObs {
        unit: 0,
        present: true,
        volts: 1_200,
        amps: 4_149,
        watts: 4_980,
        temperature: 301,
        ..UnitObs::default()
    }];
    o.planes.push(plane);

    let (address, slot) = granite_core::plane::node_location(1).unwrap();
    let mut node = NodeObs::unknown(1, address, slot);
    node.present = true;
    node.power = PowerState::On;
    node.host = HostState::On;
    node.telemetry.volts = 4_804;
    node.telemetry.amps = 1_049;
    node.telemetry.watts = 504;
    node.telemetry.watts_min = 120;
    node.telemetry.watts_max = 910;
    node.telemetry.temperature = 314;
    node.telemetry.energy_joules = 7_300;
    // The 2.2k entry of the ID table and the counts it reads.
    node.telemetry.module_class = 2;
    node.telemetry.module_id_raw = 738;
    o.nodes.push(node);

    let (address, slot) = granite_core::plane::node_location(2).unwrap();
    let mut off = NodeObs::unknown(2, address, slot);
    off.present = true;
    off.power = PowerState::Off;
    off.faults.tripped = true;
    // An ID the plane's table does not know (1700 counts sits between
    // the 4.7k and 10k entries, outside both windows): it refuses to
    // switch the slot on, and the counts it read say why (ADR 0002
    // decision 7e).
    off.id_fault = true;
    off.telemetry.module_id_raw = 1_700;
    o.nodes.push(off);

    o.probes.push(ProbeObs {
        rom: 0x28_1234_5678_9abc,
        name: "inlet".into(),
        centi_c: Some(2_537),
        ts_ms: 10,
    });
    o.probes.push(ProbeObs {
        rom: 0x28_0000_0000_0002,
        name: "outlet".into(),
        centi_c: None,
        ts_ms: 10,
    });
    o.board_temp = Stamped::new(Some(3_100), 10);
    o.vin_mv = Stamped::new(Some(12_120), 10);
    o.dry_in = Stamped::new(Some(0b0101), 10);
    o.link_up = Stamped::new(true, 10);
    o.mqtt_connected = Stamped::new(true, 10);
    o.uptime_s = Stamped::new(99, 10);

    let mut cfg = NodesCfg::default();
    cfg.nodes.push(NodeSettings {
        node: 1,
        name: "head".into(),
        ..NodeSettings::for_node(1)
    });

    let state = State::from_observed(&o, &cfg, 1_234);
    let v: Value = serde_json::from_str(&state.to_json().unwrap()).unwrap();

    assert_eq!(v["v"], json!(1));
    assert_eq!(v["ts"], json!(1234));
    // Only present nodes are listed (ADR 0004 decision 2).
    assert_eq!(v["nodes"].as_array().unwrap().len(), 2);
    assert_eq!(v["nodes"][0]["node"], json!(1));
    assert_eq!(v["nodes"][0]["name"], json!("head"));
    assert_eq!(v["nodes"][0]["plane"], json!(0));
    assert_eq!(v["nodes"][0]["slot"], json!(0));
    assert_eq!(v["nodes"][0]["unit"], json!(0));
    assert_eq!(v["nodes"][0]["power"], json!("on"));
    assert_eq!(v["nodes"][0]["host"], json!("on"));
    // Rounded telemetry: 48.0 V, 1.0 A, 50 W, 31 C, 2 Wh.
    assert_eq!(v["nodes"][0]["v"], json!(48.0));
    assert_eq!(v["nodes"][0]["a"], json!(1.0));
    assert_eq!(v["nodes"][0]["w"], json!(50));
    assert_eq!(v["nodes"][0]["w_min"], json!(12));
    assert_eq!(v["nodes"][0]["w_max"], json!(91));
    assert_eq!(v["nodes"][0]["temp_c"], json!(31));
    assert_eq!(v["nodes"][0]["energy_wh"], json!(2));
    assert_eq!(v["nodes"][0]["module_class"], json!(2));
    // The raw ID counts travel with the class, and the plane's ID
    // verdict is a field of its own: absent when there is nothing to
    // say, and never in `faults` (an empty slot reads an open ID too).
    assert_eq!(v["nodes"][0]["module_id_raw"], json!(738));
    assert!(
        v["nodes"][0].get("id_fault").is_none(),
        "{:?}",
        v["nodes"][0]
    );
    assert_eq!(v["nodes"][1]["module_id_raw"], json!(1_700));
    assert_eq!(v["nodes"][1]["id_fault"], json!(true));
    assert_eq!(v["nodes"][1]["name"], json!("node2"));
    assert_eq!(v["nodes"][1]["power"], json!("off"));
    assert_eq!(v["nodes"][1]["host"], json!("unknown"));
    assert_eq!(v["nodes"][1]["faults"], json!(["tripped"]));

    assert_eq!(v["planes"].as_array().unwrap().len(), 1);
    assert_eq!(v["planes"][0]["plane"], json!(0));
    assert_eq!(v["planes"][0]["address"], json!(48));
    assert_eq!(v["planes"][0]["type"], json!("pp48_chained"));
    assert_eq!(v["planes"][0]["firmware"], json!("0.2.1"));
    assert_eq!(v["planes"][0]["bus_v"], json!(12.0));
    assert_eq!(v["planes"][0]["temp_c"], json!(35));
    assert_eq!(v["planes"][0]["boot_count"], json!(3));
    assert_eq!(v["planes"][0]["units"][0]["present"], json!(true));
    assert_eq!(v["planes"][0]["units"][0]["v"], json!(12.0));
    assert_eq!(v["planes"][0]["units"][0]["a"], json!(4.1));
    assert_eq!(v["planes"][0]["units"][0]["w"], json!(498));

    assert_eq!(v["probes"][0]["slot"], json!(1));
    assert_eq!(v["probes"][0]["rom"], json!("0028123456789abc"));
    assert_eq!(v["probes"][0]["temp_c"], json!(25.37));
    assert_eq!(v["probes"][1]["temp_c"], Value::Null);
    assert_eq!(v["board_temp_c"], json!(31.0));
    assert_eq!(v["vin_v"], json!(12.12));
    assert_eq!(v["dry_in"], json!([true, false, true, false]));
    assert_eq!(v["link_up"], json!(true));
    assert_eq!(v["mqtt_connected"], json!(true));
    assert_eq!(v["uptime_s"], json!(99));
}

#[test]
fn plane_temp_c_is_null_when_the_core_has_no_reading() {
    let mut o = Observed::new();
    let mut with = PlaneObs::of_plane(&Plane::new(0x30));
    with.core_temperature = Some(-45);
    let mut without = PlaneObs::of_plane(&Plane::new(0x31));
    without.core_temperature = None;
    o.planes.push(with);
    o.planes.push(without);

    let state = State::from_observed(&o, &NodesCfg::default(), 0);
    let v: Value = serde_json::from_str(&state.to_json().unwrap()).unwrap();

    // A reading rounds to whole degrees, negatives away from zero.
    assert_eq!(v["planes"][0]["temp_c"], json!(-5));
    // No reading keeps the key and sets it to null, the way a probe
    // that did not answer does: granite view renders that as "-", while
    // a 0 would read as 0 C.
    assert_eq!(v["planes"][1]["temp_c"], Value::Null);
    assert!(v["planes"][1].as_object().unwrap().contains_key("temp_c"));
}

#[test]
fn rounded_telemetry_does_not_move_on_noise() {
    let mut o = Observed::new();
    let (address, slot) = granite_core::plane::node_location(1).unwrap();
    let mut node = NodeObs::unknown(1, address, slot);
    node.present = true;
    node.power = PowerState::On;
    node.telemetry.volts = 4_800;
    node.telemetry.amps = 1_000;
    node.telemetry.watts = 480;
    node.telemetry.energy_joules = 7_200;
    o.nodes.push(node);
    let before = State::from_observed(&o, &NodesCfg::default(), 0)
        .to_json()
        .unwrap();

    // A few millivolts, a few milliamps, a tenth of a watt and a minute
    // of energy at 50 W: nothing a dashboard needs to hear about.
    let node = o.node_mut(1).unwrap();
    node.telemetry.volts = 4_803;
    node.telemetry.amps = 1_004;
    node.telemetry.watts = 483;
    node.telemetry.energy_joules = 9_000;
    let after = State::from_observed(&o, &NodesCfg::default(), 0)
        .to_json()
        .unwrap();
    assert_eq!(before, after, "an on-change publisher stays quiet");

    // A real change does show up.
    let node = o.node_mut(1).unwrap();
    node.telemetry.watts = 1_480;
    let changed = State::from_observed(&o, &NodesCfg::default(), 0)
        .to_json()
        .unwrap();
    assert_ne!(before, changed);
}

#[test]
fn topic_tree() {
    let t = Topics::new("granite/default/granite-aabbcc");
    assert_eq!(t.status(), "granite/default/granite-aabbcc/status");
    assert_eq!(t.state(), "granite/default/granite-aabbcc/state");
    assert_eq!(t.event(), "granite/default/granite-aabbcc/event");
    assert_eq!(t.log(), "granite/default/granite-aabbcc/log");
    assert_eq!(t.cmd(), "granite/default/granite-aabbcc/cmd");
    assert_eq!(t.ack("c-1"), "granite/default/granite-aabbcc/ack/c-1");
    // The counters of each switch on their own topic (ADR 0006
    // components 21 and 26).
    assert_eq!(
        t.switch_counters(),
        "granite/default/granite-aabbcc/switch/counters"
    );
    assert_eq!(
        t.switch_counters_of(SwitchId::One),
        "granite/default/granite-aabbcc/switch/counters"
    );
    assert_eq!(
        t.switch_counters_of(SwitchId::Two),
        "granite/default/granite-aabbcc/switch2/counters"
    );
}

/// One switch as the snapshot holds it.
fn switch_obs(port: u8, node: u8) -> granite_core::switch::SwitchObs {
    granite_core::switch::SwitchObs {
        reachable: true,
        fw: "V200.1.8".into(),
        uptime_s: 4_000,
        mac: "1C:2A:A3:24:26:7E".into(),
        ports: vec![granite_core::switch::SwitchPortObs {
            port,
            enabled: true,
            link: true,
            speed: "2.5G".into(),
            vlan_mode: "access".into(),
            vlan: Some(100),
            node: Some(node),
            macs: Vec::new(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn state_carries_the_second_switch_only_when_there_is_one() {
    // A controller with one switch: `switch` exactly as before, and no
    // `switch2` key at all (ADR 0006 component 26).
    let mut o = Observed::new();
    o.switch = Some(switch_obs(7, 7));
    let one = State::from_observed(&o, &NodesCfg::default(), 1_000);
    let v: Value = serde_json::from_str(&one.to_json().unwrap()).unwrap();
    assert_eq!(v["switch"]["fw"], json!("V200.1.8"));
    assert_eq!(v["switch"]["ports"][0]["node"], json!(7));
    assert!(
        v.get("switch2").is_none(),
        "no second switch, no second key: {v}"
    );

    // With one, it is the same shape under its own key.
    o.switch2 = Some(switch_obs(3, 11));
    let two = State::from_observed(&o, &NodesCfg::default(), 1_000);
    let v2: Value = serde_json::from_str(&two.to_json().unwrap()).unwrap();
    assert_eq!(v2["switch"], v["switch"], "switch 1 is untouched");
    assert_eq!(v2["switch2"]["ports"][0]["port"], json!(3));
    assert_eq!(v2["switch2"]["ports"][0]["node"], json!(11));
    assert_eq!(v2["switch2"]["reachable"], json!(true));

    // Round trip: a payload with two switches parses back.
    let back: State = serde_json::from_str(&two.to_json().unwrap()).unwrap();
    assert_eq!(back.switch2, two.switch2);

    // The second switch's uptime moves on its own too, so it is not a
    // reason to republish `state`.
    let mut later = two.clone();
    later.switch2.as_mut().unwrap().uptime_s += 60;
    assert!(later.same_content(&two));
    later.switch2.as_mut().unwrap().ports[0].link = false;
    assert!(!later.same_content(&two), "a link change is a change");
}

#[test]
fn a_switch_event_says_which_switch_only_when_it_is_the_second() {
    // Switch 1: byte for byte the event a controller with one switch
    // has always published.
    roundtrip_event(
        &switch_event(
            2_000,
            SwitchId::One,
            "switch_port",
            Some(7),
            Some(7),
            Some("link up at 2.5G, admin enabled".into()),
        ),
        json!({"v":1,"ts":2000,"kind":"switch","what":"switch_port","port":7,"node":7,
               "detail":"link up at 2.5G, admin enabled"}),
    );
    // Switch 2 says so, and nothing else changes (ADR 0006 component
    // 26).
    roundtrip_event(
        &switch_event(
            2_100,
            SwitchId::Two,
            "switch_unreachable",
            None,
            None,
            Some("timeout".into()),
        ),
        json!({"v":1,"ts":2100,"kind":"switch","what":"switch_unreachable","switch":2,
               "detail":"timeout"}),
    );
}

/// A `state` built from a snapshot whose only reading is `vin_mv`.
fn state_with_vin(vin_mv: Option<u32>, ts: u64) -> State {
    let mut o = Observed::new();
    o.vin_mv = Stamped::new(vin_mv, ts);
    State::from_observed(&o, &NodesCfg::default(), ts)
}

#[test]
fn state_ignores_vin_jitter_within_the_deadband() {
    // Rev C bench 2026-11-08: 18.645 / 18.656 / 18.667 V, one ADC count
    // apart, republished `state` every second.
    let published = state_with_vin(Some(18_656), 1_000);
    for mv in [18_645, 18_667, 18_620, 18_700] {
        assert!(
            state_with_vin(Some(mv), 2_000).same_content(&published),
            "{mv} mV is within the deadband of 18656 mV"
        );
    }
}

#[test]
fn state_reports_a_vin_change_past_the_deadband() {
    let published = state_with_vin(Some(18_656), 1_000);
    assert!(!state_with_vin(Some(18_710), 2_000).same_content(&published));
    assert!(!state_with_vin(Some(18_600), 2_000).same_content(&published));
    assert!(!state_with_vin(None, 2_000).same_content(&published));
    assert!(!state_with_vin(Some(18_656), 2_000).same_content(&state_with_vin(None, 1_000)));
}

#[test]
fn state_drift_is_measured_against_the_published_value() {
    // Small steps that each stay inside the deadband still add up: the
    // comparison is with what was published, not with the last sample.
    let published = state_with_vin(Some(18_600), 1_000);
    assert!(state_with_vin(Some(18_640), 2_000).same_content(&published));
    assert!(!state_with_vin(Some(18_660), 3_000).same_content(&published));
}

#[test]
fn state_ts_and_uptime_are_not_a_change_but_other_fields_are() {
    let mut a = state_with_vin(Some(18_656), 1_000);
    let mut b = state_with_vin(Some(18_656), 9_000);
    a.uptime_s = 1;
    b.uptime_s = 9;
    assert!(b.same_content(&a));
    b.board_temp_c = Some(25.0);
    assert!(!b.same_content(&a));
}
