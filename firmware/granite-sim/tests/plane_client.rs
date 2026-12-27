//! The plane client of controller ADR 0004 decision 5, against the
//! simulated planes.
//!
//! [`granite_core::plane::PlaneClient`] is driven exactly as the
//! firmware drives it: `poll(now_ms, &mut link)` every
//! [`POLL_MS`] with a fake clock, while the planes run on their own
//! 20 Hz cycle behind [`FakePlaneLink`]. Nothing here reaches into the
//! client's state: a scenario is set up, the clock runs, and what the
//! client says through its models, its events and its finished jobs is
//! what is asserted.
//!
//! The properties, in the order ADR 0004 and ADR 0003 state them:
//!
//! - discovery finds exactly the scenario's planes, and node ids follow
//!   the straps and the slot (`8 * (addr - 0x30) + slot + 1`),
//! - the poll schedule fills the models: both state axes, the slot
//!   telemetry and the units' inputs,
//! - every verb of decision 4 ends with the right result, `force_off`
//!   on a host that ignores its button included (the rail is cut),
//! - a write whose result never comes back is resent under the same
//!   sequence number and does not run twice,
//! - a corrupted answer is retried and costs nothing but a counter,
//! - EXP_INT becomes client events and is acknowledged,
//! - a plane that reboots on its watchdog keeps its OFF slots; one that
//!   lost its power says so and gets the intended OFF put back,
//! - a unit unplugged takes its nodes absent and a replug brings them
//!   back,
//! - a config set is pushed when the plane's hash does not match,
//! - a plane firmware update runs to a confirmed image, and one the
//!   plane does not keep is reported as rolled back.

use std::path::Path;

use granite_core::hal::Switch;
use granite_core::plane::{
    BufferedImage, ClientEvent, DesiredConfig, FinishedJob, JobId, JobOutcome, Node, NodeCommand,
    PlaneClient, PlaneCommand, PowerState, SlotLatch, UpdateFailure, UpdatePolicy,
};
use granite_proto::{
    Config as ConfigRecord, EventKind, ImageState, PowerLimit, ResultCode, SlotStatus, StatusFlags,
    UnitStatus, Version,
};
use granite_sim::Scenario;
use granite_sim::planes::{FakePlaneLink, PLANE_TICK_MS};
use granite_sim::scenario::{PlaneRespond, PlaneScenario, PlaneSlotScenario};

/// How often the firmware calls `poll` \[ms\]; the plane's own cycle is
/// the same 50 ms, so one step of the harness is one step of both.
const POLL_MS: u64 = PLANE_TICK_MS;

/// The client's sequence seed. A constant here, the firmware's RNG on a
/// board (ADR 0003: the counter must not start at a fixed value).
const SEED: u32 = 0x5EED_1234;

// --- the harness ------------------------------------------------------

/// The client, the planes behind a link, and one clock for both.
struct Harness {
    link: FakePlaneLink,
    client: PlaneClient,
    now_ms: u64,
    events: Vec<ClientEvent>,
    jobs: Vec<FinishedJob>,
}

impl Harness {
    /// A harness over `scenario`, settled: the planes have run long
    /// enough for their LEDs to be called steady, and the client has
    /// discovered them and filled its models.
    fn new(scenario: &Scenario) -> Self {
        let mut link = FakePlaneLink::from_scenario(scenario);
        // The planes come up before the controller does.
        let mut now_ms = 0;
        while now_ms < 2_000 {
            now_ms += POLL_MS;
            link.tick(now_ms);
        }
        let mut harness = Harness {
            link,
            client: PlaneClient::new(SEED),
            now_ms,
            events: Vec::new(),
            jobs: Vec::new(),
        };
        harness.run(3_000);
        harness
    }

    /// Run both sides for `ms`, polling the client every [`POLL_MS`].
    fn run(&mut self, ms: u64) {
        let until = self.now_ms + ms;
        while self.now_ms < until {
            self.step();
        }
    }

    /// One step of the clock: the planes first, then the client.
    fn step(&mut self) {
        self.now_ms += POLL_MS;
        self.link.tick(self.now_ms);
        self.client.poll(self.now_ms, &mut self.link);
        self.events.append(&mut self.client.drain_events());
        self.jobs.append(&mut self.client.drain_jobs());
    }

    /// Run until `done` holds, at most `ms`. True when it did.
    fn run_until(&mut self, ms: u64, done: impl Fn(&Harness) -> bool) -> bool {
        let until = self.now_ms + ms;
        while self.now_ms < until {
            if done(self) {
                return true;
            }
            self.step();
        }
        done(self)
    }

    /// Submit a command and wait for it to finish, at most `ms`.
    fn do_verb(
        &mut self,
        command: impl Into<granite_core::plane::Command>,
        ms: u64,
    ) -> FinishedJob {
        let id = self.client.submit(self.now_ms, command);
        assert!(
            self.run_until(ms, |h| h.finished(id).is_some()),
            "the job did not finish inside {ms} ms"
        );
        self.finished(id).expect("just checked").clone()
    }

    /// Submit a command and expect it to end well.
    fn verb_ok(&mut self, command: impl Into<granite_core::plane::Command>, ms: u64) {
        let verb = {
            let c: granite_core::plane::Command = command.into();
            let verb = c.verb();
            let job = self.do_verb(c, ms);
            assert_eq!(
                job.outcome,
                JobOutcome::Done,
                "{verb} ended {:?} ({:?})",
                job.outcome,
                job.code
            );
            assert_eq!(job.code, Some(ResultCode::Ok));
            verb
        };
        let _ = verb;
    }

    /// A finished job by id.
    fn finished(&self, id: JobId) -> Option<&FinishedJob> {
        self.jobs.iter().find(|j| j.id == id)
    }

    /// One node of the client's model.
    fn node(&self, id: u8) -> &Node {
        self.client
            .node(id)
            .unwrap_or_else(|| panic!("node {id} is on a plane the client knows"))
    }

    /// The slot status word the client holds for a node.
    fn status(&self, id: u8) -> SlotStatus {
        self.node(id).status
    }

    /// True while a plane holds EXP_INT (the line is the wired OR of
    /// every plane's).
    fn int_asserted(&self) -> bool {
        self.link
            .planes()
            .any(granite_sim::planes::FakePlane::event_pending)
    }

    /// True when any event so far matches.
    fn saw(&self, matches: impl Fn(&ClientEvent) -> bool) -> bool {
        self.events.iter().any(matches)
    }

    /// True when the client has seen a plane event of this kind for a
    /// node.
    fn saw_node_kind(&self, node: u8, kind: EventKind) -> bool {
        self.saw(
            |e| matches!(e, ClientEvent::Node { node: n, kind: k, .. } if *n == node && *k == kind),
        )
    }

    /// Every log line the client has reported for one plane, in order:
    /// the plane's level and the text it wrote.
    fn log_lines(&self, address: u8) -> Vec<(u8, String)> {
        self.events
            .iter()
            .filter_map(|e| match e {
                ClientEvent::PlaneLog {
                    address: a,
                    level,
                    text,
                    ..
                } if *a == address => Some((*level, text.clone())),
                _ => None,
            })
            .collect()
    }

    /// How often one text has been reported for a plane.
    fn log_count(&self, address: u8, text: &str) -> usize {
        self.log_lines(address)
            .iter()
            .filter(|(_, t)| t == text)
            .count()
    }

    /// Forget the events and jobs collected so far.
    fn clear(&mut self) {
        self.events.clear();
        self.jobs.clear();
    }

    /// The plane behind the link, to inject a fault.
    fn fake(&mut self, address: u8) -> &mut granite_sim::planes::FakePlane {
        self.link
            .plane_mut(address)
            .unwrap_or_else(|| panic!("the scenario has a plane at {address:#04x}"))
    }
}

// --- scenarios --------------------------------------------------------

/// A plane section with the blink window shortened, so a wait on a host
/// LED is about a second rather than the five a shipped plane takes.
fn plane(address: u8, units: Vec<u8>, slots: Vec<PlaneSlotScenario>) -> PlaneScenario {
    PlaneScenario {
        address,
        units,
        blink_window_ms: Some([100, 500]),
        slots,
        faults: Vec::new(),
        ..Default::default()
    }
}

/// One slot with a module and a host.
fn slot(slot: u8, host_on: bool, load_ma: u32) -> PlaneSlotScenario {
    PlaneSlotScenario {
        slot,
        host_on,
        load_ma,
        ..Default::default()
    }
}

/// The scenario the behaviour tests run on: a plane at 0x30 with two
/// units and four running hosts, and a plane at 0x31 with one unit whose
/// B half is dark. Node ids 1-4 and 9-10.
fn scenario() -> Scenario {
    let mut scenario = Scenario {
        planes: vec![
            plane(
                0x30,
                vec![0, 1],
                (0..4).map(|s| slot(s, true, 1_000)).collect(),
            ),
            plane(
                0x31,
                vec![0],
                vec![slot(0, true, 1_300), slot(1, false, 700)],
            ),
        ],
        ..Default::default()
    };
    scenario.normalise();
    scenario
}

/// The sample scenario shipped next to the other ones.
fn sample() -> Scenario {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios/two-planes.toml");
    Scenario::load(&path).expect("the sample scenario parses")
}

/// An image of `len` bytes that is not all 0xFF, with its CRC-32.
fn image(len: usize) -> (Vec<u8>, u32) {
    let bytes: Vec<u8> = (0..len).map(|i| (i * 31 + 7) as u8).collect();
    let crc = plane_logic::crc32::crc32(&bytes);
    (bytes, crc)
}

// --- discovery and the models -----------------------------------------

#[test]
fn discovery_finds_the_scenario_planes_and_numbers_their_nodes() {
    let harness = Harness::new(&scenario());

    assert_eq!(harness.client.addresses(), vec![0x30, 0x31]);
    assert!(harness.saw(|e| matches!(
        e,
        ClientEvent::PlaneFound {
            address: 0x30,
            boot_count: 1,
            ..
        }
    )));
    assert!(harness.saw(|e| matches!(e, ClientEvent::PlaneFound { address: 0x31, .. })));

    // An address with no plane stays absent and is not an error the
    // client reports.
    assert!(harness.client.plane(0x33).is_none());
    assert!(harness.client.errors(0x33).link > 0, "it NAKed");
    assert!(!harness.client.collision_suspected(0x33));

    // Node ids follow the straps and the slot (ADR 0004 decision 2).
    assert_eq!(harness.node(1).address, 0x30);
    assert_eq!(harness.node(1).slot, 0);
    assert_eq!(harness.node(8).slot, 7);
    assert_eq!(harness.node(9).address, 0x31);
    assert_eq!(harness.node(10).slot, 1);
    assert_eq!(harness.node(11).power, PowerState::Absent, "0x31 slot 2");
    assert!(harness.client.node(17).is_none(), "0x32 has no plane");

    // Present nodes are the populated slots of the units on the chain:
    // four on 0x30, two on 0x31.
    let present: Vec<u8> = harness.client.nodes().map(|n| n.id).collect();
    assert_eq!(present, vec![1, 2, 3, 4, 9, 10]);

    let plane = harness.client.plane(0x30).expect("0x30");
    assert_eq!(
        plane.plane_type,
        Some(granite_proto::PlaneType::Pp48Chained)
    );
    assert_eq!(plane.slot_capacity, 8);
    assert_eq!(plane.units_present.bits(), 0b0011);
    assert_eq!(plane.firmware, Version::new(0, 1, 0));
    assert!(plane.core_volts > 4_000, "the 48 V input");
    assert_eq!(plane.present_units().count(), 2);
}

#[test]
fn the_poll_schedule_fills_both_axes_the_telemetry_and_the_units() {
    let mut harness = Harness::new(&scenario());

    // Both axes, from SUMMARY (ADR 0004 decision 3).
    for id in [1, 2, 3, 4, 9] {
        let node = harness.node(id);
        assert_eq!(node.power, PowerState::On, "node {id} rail");
        assert_eq!(
            node.host,
            granite_core::plane::HostState::On,
            "node {id} host"
        );
        assert!(node.telemetry.amps > 0, "node {id} draws its load");
    }
    // Plane 0x31's B half has a module and a dark host: the rail is up,
    // the host is down.
    assert_eq!(harness.node(10).power, PowerState::On);
    assert_eq!(
        harness.node(10).host,
        granite_core::plane::HostState::Off,
        "the host is dark, not unknown: its rail is up"
    );
    // A slot with no unit behind it is absent, not unknown.
    assert_eq!(harness.node(5).power, PowerState::Absent);

    // The SLOT and UNIT sweeps bring what SUMMARY does not carry.
    let node = harness.node(1);
    assert!(node.detail_ms > 0, "the SLOT block arrived");
    assert_eq!(node.telemetry.energy_boot_count, 1);
    assert!(node.telemetry.module_id_raw > 0);
    let plane = harness.client.plane(0x30).expect("0x30");
    let unit = &plane.units[0];
    assert!(unit.updated_ms > 0, "the UNIT block arrived");
    assert!(unit.is_present() && !unit.is_latched_off());
    assert!(unit.volts > 4_000, "the unit's own input");

    // The 1 Hz schedule is what it says: ten seconds of polling is
    // some tens of transactions per plane, not hundreds.
    let (reads_before, _) = harness.client.transaction_counts();
    harness.run(10_000);
    let (reads_after, _) = harness.client.transaction_counts();
    let per_plane = (reads_after - reads_before) / 2;
    assert!(
        (20..=60).contains(&per_plane),
        "{per_plane} reads per plane in ten seconds"
    );
}

#[test]
fn a_plane_that_stops_answering_is_lost_and_found_again() {
    let mut harness = Harness::new(&scenario());
    harness.clear();

    // Two dropped transactions: a NAK is absence, not noise, so it is
    // not retried, and two in a row lose the plane.
    harness.fake(0x31).drop_transactions(2);
    assert!(
        harness.run_until(5_000, |h| h.client.plane(0x31).is_none()),
        "the plane is lost after two failed transactions"
    );
    assert!(harness.saw(|e| matches!(e, ClientEvent::PlaneLost { address: 0x31 })));
    assert!(harness.client.node(9).is_none(), "its nodes went with it");
    assert_eq!(harness.client.addresses(), vec![0x30], "0x30 is untouched");
    // Bug: Modbus fault bit 0 ("a plane stopped answering") was never
    // set. The client now says which planes it is missing, the snapshot
    // carries it, and granite_core decides the bit.
    assert_eq!(harness.client.lost_addresses(), vec![0x31]);
    let mut observed = granite_core::observed::Observed::new();
    observed.refresh_planes(&harness.client);
    assert_eq!(observed.planes_lost, vec![0x31]);
    assert!(observed.any_plane_lost());
    let bits = granite_core::modbus_map::plane_faults(&observed);
    assert_eq!(
        bits & granite_core::modbus_map::fault_bits::PLANE_LOST,
        granite_core::modbus_map::fault_bits::PLANE_LOST,
        "fault bit 0 is set while a plane is missing"
    );
    assert_eq!(
        bits & granite_core::modbus_map::fault_bits::NO_PLANE,
        0,
        "0x30 still answers, so bit 7 stays clear"
    );

    // The next scan finds it again, with its nodes.
    harness.clear();
    assert!(
        harness.run_until(12_000, |h| h.client.plane(0x31).is_some()),
        "the 10 s scan finds it again"
    );
    assert!(harness.saw(|e| matches!(e, ClientEvent::PlaneFound { address: 0x31, .. })));
    assert!(harness.run_until(2_000, |h| h.node(9).power == PowerState::On));
    // And the bit clears with it.
    assert!(harness.client.lost_addresses().is_empty());
    observed.refresh_planes(&harness.client);
    assert!(!observed.any_plane_lost());
    assert_eq!(
        granite_core::modbus_map::plane_faults(&observed)
            & granite_core::modbus_map::fault_bits::PLANE_LOST,
        0
    );
}

/// A plane an operator has taken out of the frame can be forgotten, so
/// fault bit 0 stops reporting it.
#[test]
fn a_plane_that_is_gone_on_purpose_can_be_forgotten() {
    let mut harness = Harness::new(&scenario());
    harness.fake(0x31).drop_transactions(2);
    assert!(harness.run_until(5_000, |h| h.client.plane(0x31).is_none()));
    assert_eq!(harness.client.lost_addresses(), vec![0x31]);

    assert!(harness.client.forget_plane(0x31), "there was one to forget");
    assert!(harness.client.lost_addresses().is_empty());
    assert!(
        !harness.client.forget_plane(0x31),
        "and nothing to forget twice"
    );
    assert!(!harness.client.forget_plane(0x30), "0x30 is not missing");
}

#[test]
fn a_corrupted_answer_is_retried_and_the_plane_stays() {
    let mut harness = Harness::new(&scenario());
    harness.clear();
    let before = harness.client.errors(0x30).bad_crc;

    // One flipped byte per answer, twice: the read's own retries
    // (ADR 0003: three tries) swallow them.
    harness.fake(0x30).corrupt_answers(1);
    harness.run(1_200);
    harness.fake(0x30).corrupt_answers(1);
    harness.run(1_200);

    let errors = harness.client.errors(0x30);
    assert!(errors.bad_crc >= before + 2, "the CRC failures are counted");
    assert_eq!(errors.failed, 0, "no read failed for good");
    assert!(!errors.collision_suspected);
    assert!(harness.client.plane(0x30).is_some());
    assert!(!harness.saw(|e| matches!(e, ClientEvent::PlaneLost { .. })));
}

#[test]
fn an_address_that_never_answers_cleanly_is_flagged_as_a_collision() {
    let mut harness = Harness::new(&scenario());
    harness.clear();

    // Two planes on one address mix their answers: every read fails its
    // CRC while the length stays valid (ADR 0003, "Two planes in one
    // frame"). A long run of corrupted answers is the same signature.
    harness.fake(0x31).corrupt_answers(1_000);
    assert!(
        harness.run_until(10_000, |h| h.client.collision_suspected(0x31)),
        "a run of CRC failures with valid lengths is flagged"
    );
    assert!(harness.saw(|e| matches!(e, ClientEvent::AddressCollisionSuspected { address: 0x31 })));
    assert!(harness.saw(|e| matches!(e, ClientEvent::PlaneLost { address: 0x31 })));
}

// --- the verbs --------------------------------------------------------

#[test]
fn every_verb_ends_with_the_right_result() {
    let mut harness = Harness::new(&scenario());

    // on, on a node whose host is already lit: the plane has nothing to
    // do and says so at once.
    harness.verb_ok(NodeCommand::on(1), 2_000);
    assert_eq!(harness.node(1).host, granite_core::plane::HostState::On);

    // press: a raw PWR press. The host takes it and goes down.
    harness.verb_ok(
        NodeCommand::Press {
            node: 1,
            switch: Switch::Pwr,
            ms: 200,
        },
        5_000,
    );
    assert!(harness.run_until(4_000, |h| h.node(1).host
        == granite_core::plane::HostState::Off));

    // on, on a node whose host is dark: the plane waits for the LED,
    // presses PWR and waits again.
    harness.verb_ok(NodeCommand::on(1), 60_000);
    assert_eq!(harness.node(1).host, granite_core::plane::HostState::On);

    // off: the short press is enough for a host that listens.
    harness.verb_ok(NodeCommand::off(1), 20_000);
    harness.run(2_000);
    assert!(
        harness.status(1).contains(SlotStatus::ENABLED),
        "a host that obeyed its button keeps its standby rail"
    );
    assert_eq!(
        harness.client.intended_off(),
        &[] as &[u8],
        "so nothing to put back after a plane power loss"
    );

    // reset: an RST press.
    harness.verb_ok(NodeCommand::Reset { node: 2 }, 5_000);

    // cycle: rail off, wait, rail on, press if dark.
    harness.verb_ok(NodeCommand::cycle(2), 60_000);
    assert_eq!(harness.node(2).power, PowerState::On);

    // power_off / power_on: the rail and nothing else.
    harness.verb_ok(NodeCommand::PowerOff { node: 3 }, 3_000);
    assert!(harness.run_until(3_000, |h| h.node(3).power == PowerState::Off));
    assert!(!harness.status(3).contains(SlotStatus::ENABLED));
    assert_eq!(
        harness.client.intended_off(),
        &[3],
        "power_off is what the controller means to keep off"
    );
    harness.verb_ok(NodeCommand::PowerOn { node: 3 }, 3_000);
    assert!(harness.client.intended_off().is_empty());
    assert!(harness.run_until(3_000, |h| h.node(3).power == PowerState::On));

    // clear_latch: deliberate, and harmless on a slot with no latch.
    harness.verb_ok(NodeCommand::ClearLatch { node: 4 }, 3_000);

    // unit_reset: the unit's own hot-swap latch.
    harness.verb_ok(
        PlaneCommand::UnitReset {
            address: 0x30,
            unit: 1,
        },
        5_000,
    );

    // on_all: one stagger per plane, then a node-on per slot.
    let job = harness.do_verb(NodeCommand::on_all(vec![9, 10]), 90_000);
    assert_eq!(job.outcome, JobOutcome::Done, "{:?}", job.code);
    assert_eq!(harness.node(9).power, PowerState::On);
    assert_eq!(harness.node(10).power, PowerState::On);

    // plane_reboot: the plane answers nothing (it resets inside the
    // same cycle), so a delivered write is the outcome.
    harness.clear();
    let before = harness.client.plane(0x31).expect("0x31").boot_count;
    harness.verb_ok(PlaneCommand::Reboot { address: 0x31 }, 3_000);
    assert!(
        harness.run_until(20_000, |h| h
            .client
            .plane(0x31)
            .is_some_and(|p| p.boot_count > before)),
        "the plane came back with a new boot count"
    );
}

#[test]
fn a_verb_for_a_node_or_unit_that_is_not_there_fails_at_once() {
    let mut harness = Harness::new(&scenario());

    // Node 5 is on a unit that is not on the chain.
    let id = harness.client.submit(harness.now_ms, NodeCommand::on(5));
    let jobs = harness.client.drain_jobs();
    assert_eq!(jobs.len(), 1, "it never reached the link");
    assert_eq!(jobs[0].id, id);
    assert_eq!(jobs[0].outcome, JobOutcome::Absent);

    // A plane that is not there.
    harness.client.submit(harness.now_ms, NodeCommand::on(20));
    assert_eq!(harness.client.drain_jobs()[0].outcome, JobOutcome::Absent);

    // A unit that is not on the chain.
    harness.client.submit(
        harness.now_ms,
        PlaneCommand::UnitReset {
            address: 0x31,
            unit: 3,
        },
    );
    assert_eq!(harness.client.drain_jobs()[0].outcome, JobOutcome::Absent);
}

#[test]
fn force_off_cuts_the_rail_of_a_host_that_ignores_its_button() {
    let mut scenario = scenario();
    // The host in slot 0 of plane 0x31 (node 9) will not shut down.
    scenario.planes[1].slots[0].respond = PlaneRespond::IgnoresHold;
    scenario.normalise();
    let mut harness = Harness::new(&scenario);
    assert_eq!(harness.node(9).host, granite_core::plane::HostState::On);

    // force_off is node off with the timeout at zero: no short press,
    // straight to the five-second hold, then the rail (ADR 0004
    // decision 4).
    harness.verb_ok(NodeCommand::force_off(9), 30_000);
    assert!(
        !harness.status(9).contains(SlotStatus::ENABLED),
        "the rail was cut"
    );
    assert!(harness.run_until(3_000, |h| h.node(9).power == PowerState::Off));

    // A node the controller cut the rail of is what it means to keep
    // off: it is in the set the firmware persists.
    assert!(
        harness.run_until(2_000, |h| h.client.intended_off() == [9]),
        "intended off: {:?}",
        harness.client.intended_off()
    );
    assert!(harness.client.take_intent_dirty());
    assert!(!harness.client.take_intent_dirty());
}

// --- the rail the controller cuts itself -------------------------------
//
// ADR 0004, "`force_off` always ends with the rail down": the plane's
// own cut reads the host LED, and a front-panel cable that fell out
// reads exactly like a dark LED.

/// A host whose front-panel cable is not connected: no press is ever
/// felt, the LED never lights, and the slot keeps drawing a running
/// host's watts. This is the bench case of 2026-11-25 (nodes 58-60).
fn unplug_front_panel(harness: &mut Harness, address: u8, slot: u8, running_ma: u32) {
    let fake = harness.fake(address);
    fake.slot_mut(slot)
        .expect("the scenario has that slot")
        .node
        .min_press_ms = u32::MAX;
    // Its draw does not fall when the plane thinks it went dark.
    fake.set_load(slot, running_ma);
    fake.set_standby(slot, running_ma);
}

/// `off` with a soft-off window a test can wait out: the plane's own
/// default is two minutes.
fn off_soon(node: u8, escalate: granite_proto::Escalate) -> NodeCommand {
    NodeCommand::off(node).with_opts(granite_core::plane::NodeOptions {
        soft_off_s: 2,
        escalate,
        ..granite_core::plane::NodeOptions::DEFAULT
    })
}

/// The plane reports Ok (it saw no light after the hold) with the rail
/// still up, and the controller cuts it.
#[test]
fn force_off_cuts_the_rail_of_a_host_behind_a_dead_front_panel() {
    let mut harness = Harness::new(&scenario());
    // Node 10 is plane 0x31, slot 1: its host is dark from the start.
    unplug_front_panel(&mut harness, 0x31, 1, 1_000);
    harness.run(2_000);

    let job = harness.do_verb(NodeCommand::force_off(10), 30_000);
    assert_eq!(job.outcome, JobOutcome::Done);
    assert!(
        job.rail_cut,
        "the plane left the rail up, so the controller had to cut it"
    );
    assert!(
        harness.run_until(3_000, |h| !h.status(10).contains(SlotStatus::ENABLED)),
        "the rail is still up"
    );
    assert!(harness.run_until(3_000, |h| h.node(10).power == PowerState::Off));
    // A job that ended with the rail cut keeps the node off over a
    // plane that loses its intended state.
    assert!(
        harness.run_until(2_000, |h| h.client.intended_off() == [10]),
        "intended off: {:?}",
        harness.client.intended_off()
    );
}

/// The same verb on a host that does obey the hold: the rail still ends
/// up down, because standby power is not off either (ADR 0004: the
/// price of an emergency verb that cannot be fooled by the cabling).
#[test]
fn force_off_cuts_the_rail_of_a_host_that_did_shut_down() {
    let mut harness = Harness::new(&scenario());
    assert_eq!(harness.node(1).host, granite_core::plane::HostState::On);

    let job = harness.do_verb(NodeCommand::force_off(1), 30_000);
    assert_eq!(job.outcome, JobOutcome::Done);
    assert!(job.rail_cut, "the hold worked, and the rail went anyway");
    assert!(
        harness.run_until(3_000, |h| !h.status(1).contains(SlotStatus::ENABLED)),
        "force_off always ends with the rail down"
    );
    assert!(
        harness.run_until(2_000, |h| h.client.intended_off() == [1]),
        "intended off: {:?}",
        harness.client.intended_off()
    );
}

/// `off` is the graceful verb, but a dark slot that keeps drawing more
/// than `nodes.host_running_w` holds a host the plane cannot see.
#[test]
fn off_cuts_a_dark_node_that_keeps_drawing() {
    let mut harness = Harness::new(&scenario());
    unplug_front_panel(&mut harness, 0x31, 1, 1_000);
    harness.run(2_000);
    // 48 W against a 15 W threshold (the default this client starts
    // with).
    assert_eq!(harness.client.host_running_dw(), 150);

    let job = harness.do_verb(
        off_soon(10, granite_proto::Escalate::HoldPwrThenCutRail),
        30_000,
    );
    assert_eq!(job.outcome, JobOutcome::Done);
    assert!(job.rail_cut, "the host was still drawing");
    assert!(
        harness.run_until(3_000, |h| !h.status(10).contains(SlotStatus::ENABLED)),
        "the rail is still up"
    );
    assert!(
        harness.run_until(2_000, |h| h.client.intended_off() == [10]),
        "intended off: {:?}",
        harness.client.intended_off()
    );
}

/// And a host that really shut down keeps its standby rail: that is
/// what `off` is for (BMC, wake-on-LAN).
#[test]
fn off_leaves_the_rail_up_when_the_host_shut_down() {
    let mut harness = Harness::new(&scenario());
    assert_eq!(harness.node(1).host, granite_core::plane::HostState::On);

    let job = harness.do_verb(
        off_soon(1, granite_proto::Escalate::HoldPwrThenCutRail),
        30_000,
    );
    assert_eq!(job.outcome, JobOutcome::Done);
    assert!(!job.rail_cut, "nothing to cut: the host obeyed");
    // Watched for the whole confirm window and then some.
    harness.run(6_000);
    assert!(
        harness.status(1).contains(SlotStatus::ENABLED),
        "a host that obeyed its button keeps its standby rail"
    );
    assert_eq!(harness.node(1).host, granite_core::plane::HostState::Off);
    assert_eq!(
        harness.client.intended_off(),
        &[] as &[u8],
        "nothing to put back after a plane power loss"
    );
}

/// An operator who set escalation `hold` asked for no cut, and a draw
/// above the threshold does not change that.
#[test]
fn off_with_escalation_hold_never_cuts() {
    let mut harness = Harness::new(&scenario());
    unplug_front_panel(&mut harness, 0x31, 1, 1_000);
    harness.run(2_000);

    let job = harness.do_verb(off_soon(10, granite_proto::Escalate::HoldPwr), 30_000);
    assert!(!job.rail_cut, "escalation `hold` has no cut stage");
    harness.run(6_000);
    assert!(
        harness.status(10).contains(SlotStatus::ENABLED),
        "the rail came down under escalation `hold`"
    );
    assert_eq!(harness.client.intended_off(), &[] as &[u8]);

    // The threshold at 0 turns the check off for `hold_then_cut` too.
    harness.client.set_host_running_dw(0);
    let job = harness.do_verb(
        off_soon(10, granite_proto::Escalate::HoldPwrThenCutRail),
        30_000,
    );
    assert!(!job.rail_cut, "`host_running_w` = 0 is the check off");
    harness.run(6_000);
    assert!(harness.status(10).contains(SlotStatus::ENABLED));
}

/// The two explicit verbs (ADR 0004, "Two explicit verbs").
#[test]
fn the_explicit_force_verbs_do_their_half_only() {
    let mut harness = Harness::new(&scenario());
    unplug_front_panel(&mut harness, 0x31, 1, 1_000);
    harness.run(2_000);

    // The hold alone leaves the rail up, even on a host nothing can
    // switch off.
    let job = harness.do_verb(NodeCommand::force_button_off(10), 30_000);
    assert_eq!(job.outcome, JobOutcome::Done);
    assert!(!job.rail_cut);
    harness.run(6_000);
    assert!(
        harness.status(10).contains(SlotStatus::ENABLED),
        "force_button_off may not touch the rail"
    );

    // The rail alone, with no button and no waiting.
    let job = harness.do_verb(NodeCommand::force_power_off(10), 10_000);
    assert_eq!(job.outcome, JobOutcome::Done);
    assert!(job.command.hard_cut(), "no shutdown was even tried");
    assert!(
        harness.run_until(3_000, |h| !h.status(10).contains(SlotStatus::ENABLED)),
        "the rail is still up"
    );
    assert!(
        harness.run_until(2_000, |h| h.client.intended_off() == [10]),
        "intended off: {:?}",
        harness.client.intended_off()
    );
}

#[test]
fn a_write_whose_result_is_lost_is_resent_and_does_not_run_twice() {
    let mut harness = Harness::new(&scenario());
    // Node 10's host is dark; one press brings it up and a second one
    // would take it down again.
    assert_eq!(harness.node(10).host, granite_core::plane::HostState::Off);
    let (_, writes_before) = harness.client.transaction_counts();

    // The CTRL write itself is dropped: the plane never sees it, and the
    // client resends the identical frame under the same sequence number
    // (ADR 0003 decisions 3 and 4).
    harness.fake(0x31).drop_transactions(1);
    let job = harness.do_verb(
        NodeCommand::Press {
            node: 10,
            switch: Switch::Pwr,
            ms: 200,
        },
        20_000,
    );
    assert_eq!(job.outcome, JobOutcome::Done);
    let (_, writes_after) = harness.client.transaction_counts();
    assert!(
        writes_after - writes_before >= 2,
        "the write went out twice"
    );
    assert!(harness.run_until(4_000, |h| h.node(10).host
        == granite_core::plane::HostState::On));

    // And the press ran once: a second one would have shut the host
    // down again.
    harness.run(6_000);
    assert_eq!(
        harness.node(10).host,
        granite_core::plane::HostState::On,
        "the resend did not press a second time"
    );
}

// --- events -----------------------------------------------------------

#[test]
fn exp_int_becomes_client_events_and_is_acknowledged() {
    let mut harness = Harness::new(&scenario());
    // The boot events of both planes have been read and acknowledged
    // during the settle, so the shared line is free again.
    assert!(
        !harness.int_asserted(),
        "every event the planes raised has been acknowledged"
    );
    assert!(harness.saw(|e| matches!(
        e,
        ClientEvent::Plane {
            kind: EventKind::Boot,
            ..
        }
    )));
    harness.clear();

    // A press takes the host down, which the plane sees as an LED
    // change and a finished sequence.
    harness.verb_ok(
        NodeCommand::Press {
            node: 4,
            switch: Switch::Pwr,
            ms: 200,
        },
        10_000,
    );
    assert!(harness.run_until(6_000, |h| h.saw_node_kind(4, EventKind::LedChanged)));
    assert!(harness.saw_node_kind(4, EventKind::SequenceDone));
    assert!(harness.saw(|e| matches!(
        e,
        ClientEvent::JobFinished {
            outcome: JobOutcome::Done,
            ..
        }
    )));
    assert!(
        harness.run_until(3_000, |h| !h.int_asserted()),
        "EV_ACK released the line"
    );

    // An event about a slot also brings its SLOT block forward, so the
    // telemetry a reader sees is the one after the change.
    assert!(harness.node(4).detail_ms > harness.node(4).summary_ms - 2_000);
}

#[test]
fn a_tripped_power_limit_shows_as_a_fault_with_its_event() {
    let mut harness = Harness::new(&scenario());
    harness.clear();

    harness.fake(0x30).trip_power_limit(2, 0);
    assert!(
        harness.run_until(5_000, |h| h.node(3).power == PowerState::Fault),
        "the power axis is `fault` (ADR 0004 decision 3)"
    );
    assert!(harness.saw_node_kind(3, EventKind::PowerLimitTrip));
    assert!(
        harness
            .status(3)
            .contains(SlotStatus::POWER_LIMIT_TRIPPED | SlotStatus::TRIPPED)
    );
    assert_eq!(
        harness.node(3).host,
        granite_core::plane::HostState::Unknown,
        "with the rail down the LED says nothing"
    );
}

// --- what the planes keep ---------------------------------------------

#[test]
fn a_watchdog_reboot_keeps_off_slots_and_a_power_loss_re_applies_them() {
    let mut harness = Harness::new(&scenario());
    harness.verb_ok(NodeCommand::PowerOff { node: 9 }, 3_000);
    assert_eq!(harness.client.intended_off(), &[9]);
    harness.clear();

    // A watchdog reset keeps VDD, so the plane restores the OFF slot
    // from its backup registers and says nothing was lost.
    harness
        .fake(0x31)
        .reboot(plane_logic::reset_cause::WATCHDOG);
    assert!(harness.run_until(15_000, |h| {
        h.saw(|e| matches!(e, ClientEvent::PlaneRebooted { address: 0x31, .. }))
    }));
    harness.run(2_000);
    assert!(
        !harness.saw(|e| matches!(e, ClientEvent::IntendedOffReapplied { .. })),
        "nothing to re-apply: the plane kept its state"
    );
    assert!(!harness.status(9).contains(SlotStatus::ENABLED));
    assert!(
        !harness
            .client
            .plane(0x31)
            .expect("0x31")
            .intended_state_lost()
    );

    // A power loss takes the backup registers with it: the slot comes
    // back ON, the plane flags it, and the client puts the node back
    // off (ADR 0004, "What an Expert Would Ask").
    harness.clear();
    harness.fake(0x31).power_loss();
    assert!(
        harness.run_until(20_000, |h| h.saw(|e| matches!(
            e,
            ClientEvent::IntendedOffReapplied { address: 0x31, .. }
        ))),
        "the client re-applied OFF"
    );
    assert!(
        harness.run_until(5_000, |h| !h.status(9).contains(SlotStatus::ENABLED)),
        "and the rail is down again"
    );
    assert_eq!(harness.client.intended_off(), &[9]);

    // Only once per boot of the plane: the flag stays up until it
    // reboots again, and the client does not keep writing.
    let reapplies = harness
        .events
        .iter()
        .filter(|e| matches!(e, ClientEvent::IntendedOffReapplied { .. }))
        .count();
    harness.run(10_000);
    assert_eq!(
        harness
            .events
            .iter()
            .filter(|e| matches!(e, ClientEvent::IntendedOffReapplied { .. }))
            .count(),
        reapplies,
        "the re-apply happens once per plane boot"
    );
}

/// Bench, 2026-11-29: with the plane still flagging the power loss,
/// every operator `power_off` was followed about a second later by a
/// `power_off` of the controller's own (`job-12`, `job-15`, `job-16`
/// behind `poff-58`, `poff-59`, `poff-60`), and the same thing after
/// the power cycle itself turned three nodes into six jobs and three
/// `intended_off_reapplied` events. The re-apply was answering the slot
/// report composed while the cut it is driven by was still running.
#[test]
fn a_rail_off_job_is_not_answered_by_a_re_apply_of_its_own_cut() {
    let mut harness = Harness::new(&scenario());
    // The plane loses its power: the flag stays up until a reset that
    // keeps VDD, so the re-apply is armed from here on. Nothing is in
    // the intended-OFF set yet.
    harness.fake(0x31).power_loss();
    assert!(
        harness.run_until(20_000, |h| h
            .client
            .plane(0x31)
            .is_some_and(|p| p.intended_state_lost())),
        "the plane never flagged the loss"
    );
    harness.run(2_000);
    assert!(harness.client.intended_off().is_empty());
    assert!(
        harness.status(9).contains(SlotStatus::ENABLED),
        "node 9 is up"
    );
    harness.clear();

    // The operator cuts node 9's rail. That is one job and one cut: the
    // node joins the set when the job ends, and the slot report that
    // crossed the job's end is not a reason to cut it again.
    harness.verb_ok(NodeCommand::PowerOff { node: 9 }, 5_000);
    assert_eq!(harness.client.intended_off(), &[9]);
    harness.run(5_000);
    assert!(
        !harness.saw(|e| matches!(e, ClientEvent::IntendedOffReapplied { .. })),
        "the client re-applied an OFF it had just commanded itself"
    );
    assert_eq!(
        harness.jobs.len(),
        1,
        "one cut, not two: {:?}",
        harness
            .jobs
            .iter()
            .map(|j| (j.id, j.command.verb()))
            .collect::<Vec<_>>()
    );
    assert!(
        !harness.status(9).contains(SlotStatus::ENABLED),
        "and the rail is down"
    );
}

/// A rail-on verb the plane accepted whose slot ends latched is not
/// `done` (ADR 0004, "As built"): the plane answers `ok` to a 0x40
/// enable that reached the expander, and a latched slot then sits dark.
#[test]
fn a_rail_on_whose_slot_ends_latched_fails_and_names_the_latch() {
    let mut harness = Harness::new(&scenario());
    // Node 3 is slot 2 of 0x30. Its rail goes down first, so the
    // `power_on` really switches it on.
    harness.verb_ok(NodeCommand::PowerOff { node: 3 }, 5_000);
    harness.run(1_000);
    harness.clear();

    // The module's OV comparator holds OV_KILL low for far longer than
    // the plane's switch-on blanking, so the slot comes up latched -
    // which is the hardware failure this check exists for.
    harness
        .fake(0x30)
        .slot_mut(2)
        .expect("slot 2")
        .startup_ov_kill_ms = 60_000;

    let job = harness.do_verb(NodeCommand::PowerOn { node: 3 }, 20_000);
    assert_eq!(
        job.outcome,
        JobOutcome::Failed,
        "a plane result of {:?} is not a rail that is up",
        job.code
    );
    assert_eq!(job.code, Some(ResultCode::Ok), "the plane took the write");
    assert_eq!(job.latched, Some(SlotLatch::Tripped));
    assert!(harness.status(3).contains(SlotStatus::TRIPPED));
    // The bookkeeping is unchanged: a rail-on verb leaves the set,
    // whatever its outcome.
    assert!(harness.client.intended_off().is_empty());
}

/// The same for the latch one step up: the plane holds a faulted unit's
/// hot-swap off, so no `on` of either of its slots can bring a rail up
/// and only `unit_reset` lifts it (ADR 0005 decision 3).
#[test]
fn a_rail_on_on_a_latched_unit_fails_and_names_the_unit_latch() {
    let mut harness = Harness::new(&scenario());
    harness.clear();

    // Unit 1 of 0x30 carries nodes 3 and 4.
    harness.fake(0x30).fault_unit_hot_swap(1, true);
    assert!(
        harness.run_until(15_000, |h| h
            .client
            .plane(0x30)
            .and_then(|p| p.units.get(1).copied())
            .is_some_and(|u| u.status.contains(UnitStatus::HOT_SWAP_LATCHED_OFF))),
        "the plane latched the unit off"
    );
    harness.clear();

    let job = harness.do_verb(NodeCommand::PowerOn { node: 3 }, 20_000);
    assert_eq!(job.outcome, JobOutcome::Failed, "{:?}", job.code);
    assert_eq!(job.latched, Some(SlotLatch::UnitLatchedOff));
}

/// And a rail-on verb on a healthy slot still reports `done`: the check
/// costs the job the wait for one SUMMARY and nothing else.
#[test]
fn a_rail_on_whose_slot_is_clean_still_reports_done() {
    let mut harness = Harness::new(&scenario());
    harness.verb_ok(NodeCommand::PowerOff { node: 4 }, 5_000);
    harness.run(1_000);
    harness.clear();

    let job = harness.do_verb(NodeCommand::PowerOn { node: 4 }, 20_000);
    assert_eq!(job.outcome, JobOutcome::Done, "{:?}", job.code);
    assert_eq!(job.latched, None);
    assert!(harness.run_until(5_000, |h| h.node(4).power == PowerState::On));
}

#[test]
fn a_failed_on_still_takes_the_node_out_of_the_intended_off_set() {
    // Bench, 2026-11-25: node57's plane had lost its state, the node was
    // in the set, and `on` with no host to wake ended `sequence_failed`
    // after the LED wait. The client then saw the rail up on a node it
    // still wanted off and cut it again. The user asked for the rail;
    // a host that did not light is not a reason to fight that.
    let mut harness = Harness::new(&scenario());
    harness.verb_ok(NodeCommand::PowerOff { node: 9 }, 3_000);
    harness.fake(0x31).power_loss();
    assert!(
        harness.run_until(20_000, |h| h.saw(|e| matches!(
            e,
            ClientEvent::IntendedOffReapplied { address: 0x31, .. }
        ))),
        "the client re-applied OFF"
    );
    assert!(harness.run_until(5_000, |h| !h.status(9).contains(SlotStatus::ENABLED)));
    assert!(
        harness
            .client
            .plane(0x31)
            .expect("0x31")
            .intended_state_lost(),
        "the plane still flags the loss, so the re-apply stays armed"
    );

    // No host behind the slot (no press is ever felt): the plane brings
    // the rail up, waits for a light that never comes and fails the
    // sequence.
    harness.fake(0x31).slot_mut(0).expect("slot 0").node.min_press_ms = u32::MAX;
    harness.clear();
    let job = harness.do_verb(NodeCommand::on(9), 120_000);
    assert_ne!(job.outcome, JobOutcome::Done, "no host, so `on` cannot succeed");
    assert!(harness.client.intended_off().is_empty(), "the node left the set");

    harness.run(10_000);
    assert!(
        !harness.saw(|e| matches!(e, ClientEvent::IntendedOffReapplied { .. })),
        "nothing re-applied after the user's `on`"
    );
    assert!(harness.status(9).contains(SlotStatus::ENABLED), "the rail stays up");
}

#[test]
fn a_failed_force_off_that_cut_the_rail_stays_in_the_intended_off_set() {
    // ADR 0004, "`force_off` always ends with the rail down": `rail_cut`
    // is about the attempt, and "a job that ended with the rail cut is
    // also inserted directly, so the re-apply can never bring such a
    // node back". With escalation `none` that is every force_off: the
    // plane's sequence is `failed` by definition - it never saw the host
    // go dark - and the controller's own cut stage is what took the
    // rail. The outcome check used to come first, so the node never
    // reached the set and the re-apply after `intended_state_lost`
    // brought it back up.
    let mut harness = Harness::new(&scenario());
    // Node 9 is plane 0x31, slot 0: a host that feels no press at all,
    // so nothing the plane does can make it go dark.
    harness.fake(0x31).slot_mut(0).expect("slot 0").node.min_press_ms = u32::MAX;
    harness.run(2_000);
    assert!(harness.status(9).contains(SlotStatus::ENABLED));

    let job = harness.do_verb(
        NodeCommand::force_off(9).with_opts(granite_core::plane::NodeOptions {
            escalate: granite_proto::Escalate::None,
            ..granite_core::plane::NodeOptions::DEFAULT
        }),
        30_000,
    );
    assert_eq!(
        job.outcome,
        JobOutcome::Failed,
        "the plane's own sequence cannot end well here"
    );
    assert!(job.rail_cut, "and the controller cut the rail itself");
    assert!(
        harness.run_until(3_000, |h| !h.status(9).contains(SlotStatus::ENABLED)),
        "force_off always ends with the rail down"
    );
    assert!(
        harness.run_until(2_000, |h| h.client.intended_off() == [9]),
        "intended off: {:?}",
        harness.client.intended_off()
    );

    // The plane loses its state: the re-apply has to take the rail away
    // again rather than leave a node the operator cut running.
    harness.clear();
    harness.fake(0x31).power_loss();
    assert!(
        harness.run_until(20_000, |h| h.saw(|e| matches!(
            e,
            ClientEvent::IntendedOffReapplied { address: 0x31, .. }
        ))),
        "the client never re-applied OFF"
    );
    assert!(
        harness.run_until(5_000, |h| !h.status(9).contains(SlotStatus::ENABLED)),
        "the node came back up and stayed up"
    );
}

#[test]
fn a_persisted_intended_off_set_is_re_applied_to_a_plane_that_lost_its_state() {
    // The controller rebooted too: the set comes from NVS and the
    // planes are found fresh, flagging "intended state lost" because
    // their backup registers were empty at power-on.
    let mut link = FakePlaneLink::from_scenario(&scenario());
    let mut now_ms = 0;
    while now_ms < 2_000 {
        now_ms += POLL_MS;
        link.tick(now_ms);
    }
    let mut harness = Harness {
        link,
        client: PlaneClient::new(SEED),
        now_ms,
        events: Vec::new(),
        jobs: Vec::new(),
    };
    harness.client.load_intended_off(&[2, 9]);
    assert!(
        !harness.client.take_intent_dirty(),
        "a load is not a change to store back"
    );

    // Both planes get their OFF nodes back. The client keeps at it
    // while a slot it wants off reports itself enabled, so a plane that
    // was busy with its own boot sequence may take a couple of goes.
    let down = |h: &Harness, id: u8| {
        h.client
            .node(id)
            .is_some_and(|node| node.summary_ms != 0 && !node.status.contains(SlotStatus::ENABLED))
    };
    assert!(
        harness.run_until(15_000, |h| down(h, 2) && down(h, 9)),
        "the rails never went down again"
    );
    for address in [0x30u8, 0x31] {
        assert!(
            harness.saw(|e| matches!(
                e,
                ClientEvent::IntendedOffReapplied { address: a, .. } if *a == address
            )),
            "plane {address:#x} never got its OFF back"
        );
    }
    // And once the rails are down it stops: nothing to put back.
    let before = harness
        .events
        .iter()
        .filter(|e| matches!(e, ClientEvent::IntendedOffReapplied { .. }))
        .count();
    harness.run(10_000);
    assert_eq!(
        harness
            .events
            .iter()
            .filter(|e| matches!(e, ClientEvent::IntendedOffReapplied { .. }))
            .count(),
        before,
        "the re-apply stops once the slots are off"
    );
    assert_eq!(harness.client.intended_off(), &[2, 9]);
}

#[test]
fn a_unit_unplugged_takes_its_nodes_absent_and_a_replug_brings_them_back() {
    let mut harness = Harness::new(&scenario());
    harness.verb_ok(NodeCommand::PowerOff { node: 3 }, 3_000);
    harness.clear();

    // Unit 1's chain cable comes out: no 3V3, so the expander forgets
    // its outputs and the slots are gone.
    harness.fake(0x30).set_unit_power(1, false);
    assert!(
        harness.run_until(10_000, |h| h.node(3).power == PowerState::Absent),
        "a node without its unit is absent"
    );
    assert!(harness.saw(|e| matches!(
        e,
        ClientEvent::Unit {
            unit: 1,
            kind: EventKind::UnitLost,
            ..
        }
    )));
    let plane = harness.client.plane(0x30).expect("0x30");
    assert!(plane.units[1].status.contains(UnitStatus::LOST));
    assert!(plane.flags.contains(StatusFlags::ANY_UNIT_FAULT));
    assert_eq!(
        harness.client.nodes().map(|n| n.id).collect::<Vec<_>>(),
        vec![1, 2, 9, 10],
        "the absent nodes are not listed"
    );

    // A command for a node whose unit is gone fails without a write.
    harness.client.submit(harness.now_ms, NodeCommand::on(3));
    assert_eq!(harness.client.drain_jobs()[0].outcome, JobOutcome::Absent);

    // And back in: the plane puts the OFF slot back off by itself
    // (ADR 0002 decision 4), and the client sees the unit again.
    harness.clear();
    harness.fake(0x30).set_unit_power(1, true);
    assert!(
        harness.run_until(15_000, |h| h.node(4).power == PowerState::On),
        "the unit's other node came back on"
    );
    assert!(harness.saw(|e| matches!(
        e,
        ClientEvent::Unit {
            unit: 1,
            kind: EventKind::UnitPresent,
            ..
        }
    )));
    assert_eq!(
        harness.node(3).power,
        PowerState::Off,
        "OFF went back OFF without the controller asking"
    );
    // The slot did carry power for the cycle or two between the unit's
    // 3V3 and the plane's OFF write, but not for the second
    // `powered_while_off` asks for, so nothing was published for it
    // (`Node::track_powered_while_off`).
    assert!(!harness.node(3).powered_while_off);
}

/// The PP-48 bench case of 2026-12-01: one unit's expander resets or
/// browns out while the plane runs, with the unit's 3V3 and everything
/// else on its segment untouched. The part keeps answering with every
/// pin an input, so the slot the controller holds off has its rail back
/// under it.
///
/// The plane reads the configuration registers back - once a second,
/// and at once when a slot that is off shows power good - so it notices
/// by itself, says `unit_reset_seen` and puts the OFF line back.
#[test]
fn an_expander_that_resets_mid_run_is_noticed_and_undone() {
    let mut harness = Harness::new(&scenario());
    harness.verb_ok(NodeCommand::PowerOff { node: 3 }, 3_000);
    // The verb's result comes back before the next SUMMARY does, so the
    // node reads off once the plane has reported the cut rail.
    assert!(harness.run_until(3_000, |h| h.node(3).power == PowerState::Off));
    harness.clear();

    harness.fake(0x30).reset_unit_expander(1);
    assert!(
        harness.run_until(5_000, |h| h.saw(|e| matches!(
            e,
            ClientEvent::Unit {
                unit: 1,
                kind: EventKind::UnitResetSeen,
                ..
            }
        ))),
        "the plane said what it found"
    );
    assert!(
        harness.run_until(5_000, |h| h.node(3).power == PowerState::Off
            && !h.status(3).contains(SlotStatus::PGD)),
        "and the slot is off again: {:?}",
        harness.node(3).power
    );
    // The other slot of the unit lost nothing, so there is no `pgd_lost`
    // to make the client fetch the log by itself: ask for it.
    assert!(!harness.saw(|e| matches!(
        e,
        ClientEvent::Node {
            kind: EventKind::PgdLost,
            ..
        }
    )));
    assert!(harness.client.request_plane_log(0x30));
    assert!(
        harness.run_until(5_000, |h| h
            .log_lines(0x30)
            .iter()
            .any(|(_, text)| text == "unit reset seen 1")),
        "with the reason in its log: {:?}",
        harness.log_lines(0x30)
    );
}

// --- config -----------------------------------------------------------

#[test]
fn a_config_set_is_pushed_when_the_plane_hash_does_not_match() {
    let mut harness = Harness::new(&scenario());
    let before = harness.client.plane(0x30).expect("0x30").config_hash;
    harness.clear();

    harness.client.set_plane_config(
        0x30,
        DesiredConfig::new(
            vec![
                ConfigRecord::PowerLimit(PowerLimit {
                    slot: 0,
                    watts: 7_500,
                }),
                ConfigRecord::PowerLimit(PowerLimit {
                    slot: 1,
                    watts: 7_500,
                }),
            ],
            None,
        ),
    );
    assert!(
        harness.run_until(5_000, |h| h
            .saw(|e| matches!(e, ClientEvent::ConfigPushed { address: 0x30, .. }))),
        "the set went out and the hash moved"
    );
    let plane = harness.client.plane(0x30).expect("0x30");
    assert_ne!(plane.config_hash, before);
    assert_eq!(
        harness
            .client
            .plane_config(0x30)
            .expect("the set")
            .stored_hash(),
        Some(plane.config_hash),
        "the client remembers the hash this set produces"
    );
    assert!(harness.saw(|e| matches!(
        e,
        ClientEvent::Plane {
            kind: EventKind::ConfigStored,
            ..
        }
    )));
    // The limit really landed on the slot.
    assert!(
        harness.run_until(12_000, |h| h.node(1).telemetry.power_limit == 7_500),
        "the plane put the limit in force"
    );

    // And nothing more is written: the hash matches now.
    harness.clear();
    let (_, writes) = harness.client.transaction_counts();
    harness.run(10_000);
    let (_, writes_after) = harness.client.transaction_counts();
    assert_eq!(writes, writes_after, "no second push");

    // A plane that comes back with the same set is left alone: the
    // client was given the hash, so it does not write at all.
    let hash = harness.client.plane(0x30).expect("0x30").config_hash;
    let mut second = PlaneClient::new(SEED ^ 1);
    second.set_plane_config(
        0x30,
        DesiredConfig::new(
            vec![ConfigRecord::PowerLimit(PowerLimit {
                slot: 0,
                watts: 7_500,
            })],
            Some(hash),
        ),
    );
    harness.client = second;
    harness.clear();
    let (_, writes) = harness.client.transaction_counts();
    harness.run(5_000);
    let (_, after) = harness.client.transaction_counts();
    assert!(
        after - writes <= 2,
        "only the event acknowledgements, no config write"
    );
    assert!(!harness.saw(|e| matches!(e, ClientEvent::ConfigPushed { .. })));
}

// --- firmware updates -------------------------------------------------

#[test]
fn a_plane_firmware_update_runs_to_a_confirmed_image() {
    let mut harness = Harness::new(&scenario());
    let (bytes, crc) = image(2_048);
    let version = Version::new(0, 2, 0);
    harness.clear();
    assert_eq!(harness.client.policy(), UpdatePolicy::Manual);
    assert_eq!(
        harness.client.update_candidates(Version::new(0, 1, 0)),
        Vec::<u8>::new(),
        "both planes run that version already"
    );
    assert_eq!(harness.client.update_candidates(version), vec![0x30, 0x31]);

    let boot_before = harness.client.plane(0x31).expect("0x31").boot_count;
    harness
        .client
        .start_update(
            harness.now_ms,
            0x31,
            Box::new(BufferedImage::new(bytes.clone(), crc, version)),
        )
        .expect("the plane is there and idle");
    // One at a time (ADR 0004 decision 8).
    assert!(
        harness
            .client
            .start_update(
                harness.now_ms,
                0x30,
                Box::new(BufferedImage::new(bytes.clone(), crc, version))
            )
            .is_err()
    );

    assert!(
        harness.run_until(60_000, |h| h
            .saw(|e| matches!(e, ClientEvent::UpdateConfirmed { address: 0x31, .. }))),
        "the update did not finish: {:?}",
        harness.client.update_stage()
    );
    assert!(harness.client.update_stage().is_none());

    // The image is in the plane's slot, the plane rebooted into it and
    // the client confirmed it.
    let fake = harness.fake(0x31);
    assert_eq!(fake.sim.dev.update.image(2_048), &bytes[..]);
    assert!(fake.sim.dev.update.booted);
    assert!(fake.resets >= 1, "the swap took a reset");
    let plane = harness.client.plane(0x31).expect("0x31");
    assert!(plane.boot_count > boot_before);
    assert_eq!(plane.image_state, ImageState::Confirmed);
    assert!(harness.saw(|e| matches!(
        e,
        ClientEvent::Plane {
            kind: EventKind::ImageConfirmed,
            ..
        }
    )));

    // The other plane is still there and still polled.
    assert_eq!(harness.client.addresses(), vec![0x30, 0x31]);
    assert_eq!(harness.node(1).power, PowerState::On);
}

#[test]
fn an_update_whose_plane_comes_back_different_is_not_confirmed_and_rolls_back() {
    let mut harness = Harness::new(&scenario());
    let (bytes, crc) = image(1_024);
    let version = Version::new(0, 3, 0);
    harness.clear();

    harness
        .client
        .start_update(
            harness.now_ms,
            0x30,
            Box::new(BufferedImage::new(bytes.clone(), crc, version)),
        )
        .expect("the plane is there and idle");

    // While the image goes over, a unit board is unplugged. The plane
    // that comes back has fewer units than the one that went down, so
    // the client refuses to confirm (ADR 0004 decision 8) and the
    // plane's own probation rolls the image back.
    assert!(harness.run_until(30_000, |h| matches!(
        h.client.update_stage(),
        Some((_, granite_core::plane::UpdateStage::Sending, p)) if p > 20
    )));
    harness.fake(0x30).set_unit_power(1, false);

    assert!(
        harness.run_until(60_000, |h| h.saw(|e| matches!(
            e,
            ClientEvent::UpdateFailed {
                address: 0x30,
                reason: UpdateFailure::UnitsChanged,
                ..
            }
        ))),
        "the client should refuse to confirm: {:?}",
        harness.client.update_stage()
    );
    assert!(harness.client.update_stage().is_none());

    // The probation runs out, the plane resets and the bootloader puts
    // the old image back.
    assert!(
        harness.run_until(plane_logic::plane::PROBATION_MS + 20_000, |h| h
            .client
            .plane(0x30)
            .is_some_and(|p| p.image_state == ImageState::RolledBack)),
        "the plane rolled back on its own"
    );
    assert!(
        harness.saw(|e| matches!(
            e,
            ClientEvent::Plane {
                kind: EventKind::RolledBack,
                ..
            }
        )) || harness.client.plane(0x30).expect("0x30").image_state == ImageState::RolledBack
    );
    assert!(!harness.fake(0x30).sim.dev.update.unconfirmed);
}

#[test]
fn an_update_is_refused_while_a_sequence_runs() {
    let mut harness = Harness::new(&scenario());
    let (bytes, crc) = image(512);
    let version = Version::new(0, 2, 0);

    // A node off on a host that will not listen keeps a sequence
    // running for a while.
    harness.client.submit(harness.now_ms, NodeCommand::off(9));
    assert!(harness.run_until(5_000, |h| {
        h.client.plane(0x31).is_some_and(|p| p.sequence_running())
    }));
    let refused = harness.client.start_update(
        harness.now_ms,
        0x31,
        Box::new(BufferedImage::new(bytes.clone(), crc, version)),
    );
    assert!(matches!(
        refused,
        Err(granite_core::plane::UpdateRefused::SequenceRunning)
            | Err(granite_core::plane::UpdateRefused::CommandsInFlight)
    ));

    // And an address with no plane is refused outright.
    assert_eq!(
        harness.client.start_update(
            harness.now_ms,
            0x35,
            Box::new(BufferedImage::new(bytes.clone(), crc, version))
        ),
        Err(granite_core::plane::UpdateRefused::PlaneAbsent)
    );
}

// --- the sample scenario ----------------------------------------------

#[test]
fn the_sample_scenario_runs_through_its_faults() {
    let mut harness = Harness::new(&sample());
    assert_eq!(harness.client.addresses(), vec![0x30, 0x31]);
    assert_eq!(
        harness
            .client
            .plane(0x30)
            .expect("0x30")
            .units_present
            .bits(),
        0b1111
    );
    // Eight slots on four units; slot 5 has no module, so seven nodes.
    let present: Vec<u8> = harness
        .client
        .nodes()
        .filter(|n| n.address == 0x30)
        .map(|n| n.id)
        .collect();
    assert_eq!(present, vec![1, 2, 3, 4, 5, 7, 8]);
    assert_eq!(harness.node(4).host, granite_core::plane::HostState::Sleep);

    // The scenario's faults land on the client's models as it runs: a
    // dropped read, a corrupted answer, a unit out and back, a power
    // limit trip and a plane that loses its power.
    harness.run(100_000);
    assert!(harness.client.errors(0x30).bad_crc > 0);
    assert!(harness.saw(|e| matches!(
        e,
        ClientEvent::Unit {
            kind: EventKind::UnitLost,
            ..
        }
    )));
    assert!(harness.saw_node_kind(7, EventKind::PowerLimitTrip));
    assert_eq!(harness.node(7).power, PowerState::Fault);
    assert!(harness.saw(
        |e| matches!(e, ClientEvent::PlaneRebooted { address: 0x31, .. })
            || matches!(e, ClientEvent::PlaneFound { address: 0x31, .. })
    ));
    assert!(
        harness
            .client
            .plane(0x31)
            .expect("0x31")
            .intended_state_lost()
    );
}

// --- the plane's own log ring -----------------------------------------

/// ADR 0004, "Plane log readout": a plane event that says something went
/// wrong brings the plane's LOG block in, its lines arrive as
/// [`ClientEvent::PlaneLog`] with the plane's own text and level, and a
/// second read of the same ring reports nothing twice.
///
/// The bench case this was written for: a unit's hot-swap latched off and
/// nobody could see what the plane saw.
#[test]
fn a_latched_unit_puts_the_planes_log_lines_through_once() {
    const LATCHED: &str = "unit fault, hot-swap held off 1";

    let mut harness = Harness::new(&scenario());
    harness.clear();

    harness.fake(0x30).fault_unit_hot_swap(1, true);
    assert!(
        harness.run_until(15_000, |h| h.saw(|e| matches!(
            e,
            ClientEvent::Unit {
                address: 0x30,
                kind: EventKind::UnitHotSwapLatchedOff,
                ..
            }
        ))),
        "the plane latched the unit off"
    );
    assert!(
        harness.run_until(10_000, |h| h.log_count(0x30, LATCHED) == 1),
        "the client read the plane's log: {:?}",
        harness.log_lines(0x30)
    );

    // The level is the plane's own: this line is an error (1).
    assert!(
        harness
            .log_lines(0x30)
            .iter()
            .any(|(level, text)| *level == 1 && text == LATCHED),
        "{:?}",
        harness.log_lines(0x30)
    );

    // Every read returns the whole ring, so a read on demand must not
    // report a line a second time.
    assert!(harness.client.request_plane_log(0x30));
    harness.run(10_000);
    assert_eq!(
        harness.log_count(0x30, LATCHED),
        1,
        "a second read reported the same line again: {:?}",
        harness.log_lines(0x30)
    );

    // And the client keeps the ring for a reader (`plane_log`,
    // `GET /api/v1/planes/<n>/log`).
    let cached = harness.client.plane_log(0x30);
    assert!(
        cached.iter().any(|l| l.text == LATCHED),
        "the cache holds the ring: {cached:?}"
    );
    assert!(
        cached.iter().all(|l| l.uptime_ms > 0),
        "every line carries the plane's clock: {cached:?}"
    );

    // An address with no plane cannot be asked.
    assert!(!harness.client.request_plane_log(0x33));
    assert!(harness.client.plane_log(0x33).is_empty());
}

/// A latched overvoltage is read out the same way, and a plane that
/// reboots starts a new ring whose lines all come through.
#[test]
fn a_slot_trip_and_a_reboot_are_read_out_of_the_log() {
    let mut harness = Harness::new(&scenario());
    harness.clear();

    harness.fake(0x30).trip_slot(1);
    assert!(
        harness.run_until(15_000, |h| h.log_count(0x30, "slot tripped 1") >= 1),
        "the plane's own line about the latch: {:?}",
        harness.log_lines(0x30)
    );

    // A plane that restarts starts its ring again; the boot line of the
    // new boot is reported, once.
    harness.clear();
    harness
        .fake(0x31)
        .reboot(plane_logic::reset_cause::WATCHDOG);
    assert!(
        harness.run_until(20_000, |h| h.log_count(0x31, "boot 2") == 1),
        "the new boot's line came through: {:?}",
        harness.log_lines(0x31)
    );
    // The log line is armed by the plane's own boot event, which can
    // arrive before the client has re-read INFO, so the reboot event
    // itself may still be on its way.
    assert!(
        harness.run_until(10_000, |h| h.saw(|e| matches!(
            e,
            ClientEvent::PlaneRebooted { address: 0x31, .. }
        ))),
        "and the reboot itself is still an event"
    );
    assert!(harness.client.request_plane_log(0x31));
    harness.run(10_000);
    assert_eq!(
        harness.log_count(0x31, "boot 2"),
        1,
        "the ring of the new boot is reported once: {:?}",
        harness.log_lines(0x31)
    );
}

/// The read is armed, never scheduled: a plane nothing is wrong with is
/// never asked for its log, and a plane that faults in a loop costs one
/// read every few seconds and no more.
#[test]
fn the_log_is_read_on_demand_and_rate_limited() {
    let mut harness = Harness::new(&scenario());
    // Settled: whatever the planes said at discovery has been read.
    harness.run(5_000);
    harness.clear();
    let (reads, _) = harness.client.transaction_counts();
    harness.run(5_000);
    assert!(
        harness.log_lines(0x30).is_empty() && harness.log_lines(0x31).is_empty(),
        "a healthy plane is never asked for its log: {:?}",
        harness.log_lines(0x30)
    );

    // One read on demand, and asking ten times inside the rate-limit
    // window is still one read.
    let idle_reads = harness.client.transaction_counts().0 - reads;
    for _ in 0..10 {
        assert!(harness.client.request_plane_log(0x30));
        harness.run(100);
    }
    let busy_reads = harness.client.transaction_counts().0 - reads - idle_reads;
    assert!(
        busy_reads <= idle_reads + 2,
        "ten requests in a second cost {busy_reads} reads against {idle_reads} idle ones"
    );
    assert!(
        !harness.client.plane_log(0x30).is_empty(),
        "but one of them did read the ring"
    );
}

// --- nodes without a front panel --------------------------------------

/// ADR 0004, "Nodes without a front panel": the verbs become rail-only
/// plane commands, nothing ever presses a button, and the host axis
/// stays `unknown` because there is no LED to read.
///
/// Node 10 (plane 0x31, slot 1) plays the part: its host is dark in the
/// scenario, and `min_press_ms = u32::MAX` makes it a host that feels no
/// press at all - which is what a cable that is not there looks like.
#[test]
fn a_node_without_a_front_panel_is_driven_by_its_rail_alone() {
    use granite_core::plane::{HostState, NodeOptions};
    use granite_proto::CrossCheck;

    let mut harness = Harness::new(&scenario());
    // Bit 9 is node 10 (bit id - 1).
    harness.client.set_no_front_panel(1 << 9);
    assert_eq!(harness.client.no_front_panel(), 1 << 9);
    harness
        .fake(0x31)
        .slot_mut(1)
        .expect("slot 1")
        .node
        .min_press_ms = u32::MAX;
    let opts = NodeOptions::DEFAULT.without_front_panel();

    // The host axis says nothing about such a node, rail up or down.
    assert_eq!(harness.node(10).power, PowerState::On);
    assert_eq!(harness.node(10).host, HostState::Unknown);
    // Node 9, which has its front panel, is unchanged.
    assert_eq!(harness.node(9).host, HostState::On);

    // off: the rail goes down, and the client knows it means to keep it
    // down (the intended-OFF set of ADR 0004).
    let job = harness.do_verb(NodeCommand::off(10).with_opts(opts), 10_000);
    assert_eq!(job.outcome, JobOutcome::Done, "{:?}", job.code);
    assert!(job.command.hard_cut(), "the result is a hard cut");
    assert!(harness.run_until(5_000, |h| h.node(10).power == PowerState::Off));
    assert!(!harness.status(10).contains(SlotStatus::ENABLED));
    assert!(
        harness.run_until(3_000, |h| h.client.intended_off() == [10]),
        "intended off: {:?}",
        harness.client.intended_off()
    );

    // on: the rail comes back, nothing waits for a host, and the node
    // leaves the intended-OFF set.
    let job = harness.do_verb(NodeCommand::on(10).with_opts(opts), 10_000);
    assert_eq!(job.outcome, JobOutcome::Done, "{:?}", job.code);
    assert!(!job.command.hard_cut());
    assert!(harness.run_until(5_000, |h| h.node(10).power == PowerState::On));
    assert!(harness.client.intended_off().is_empty());
    assert_eq!(harness.node(10).host, HostState::Unknown);

    // cycle: the rail goes down, waits out the cycle delay and comes
    // back, as one job of the controller's own.
    let id = harness
        .client
        .submit(harness.now_ms, NodeCommand::cycle(10).with_opts(opts));
    assert!(
        harness.run_until(10_000, |h| h.node(10).power == PowerState::Off),
        "the rail goes down first"
    );
    assert!(
        harness.run_until(30_000, |h| h.finished(id).is_some()),
        "the cycle did not finish"
    );
    let job = harness.finished(id).expect("the cycle finished").clone();
    assert_eq!(job.outcome, JobOutcome::Done, "{:?}", job.code);
    assert!(job.command.hard_cut(), "a cycle with no shutdown either");
    assert!(harness.run_until(5_000, |h| h.node(10).power == PowerState::On));

    // Through all of that, no press ever reached the host and no LED
    // cross-check was raised: the plane never ran a node sequence on
    // the slot.
    let slot = harness.fake(0x31).slot_mut(1).expect("slot 1");
    assert_eq!(slot.node.last_press_ms(), 0, "a button was pressed");
    assert_eq!(slot.node.held_ms(), 0);
    assert!(
        !harness
            .node(10)
            .telemetry
            .cross
            .contains(CrossCheck::NO_LED_AFTER_CYCLE),
        "no sequence waited for a light"
    );

    // And a node that has its front panel behaves exactly as before:
    // its `on` presses PWR and the host comes up.
    harness.verb_ok(NodeCommand::force_off(9), 30_000);
    assert!(harness.run_until(5_000, |h| h.node(9).host != HostState::On));
    harness.verb_ok(NodeCommand::on(9), 60_000);
    assert!(harness.run_until(10_000, |h| h.node(9).host == HostState::On));
    assert!(
        harness
            .fake(0x31)
            .slot_mut(0)
            .expect("slot 0")
            .node
            .last_press_ms()
            > 0,
        "the node with a front panel was pressed"
    );
}

#[test]
fn an_off_verb_on_a_rail_that_is_already_off_is_done_without_a_write() {
    use granite_core::jobs::JobLog;
    use granite_core::msg::CommandKind;
    use granite_core::plane::NodeOptions;

    let mut harness = Harness::new(&scenario());
    harness.client.set_no_front_panel(1 << 9);
    let opts = NodeOptions::DEFAULT.without_front_panel();

    // The rail goes down once, for real: a hard cut.
    let job = harness.do_verb(NodeCommand::off(10).with_opts(opts), 10_000);
    assert_eq!(job.outcome, JobOutcome::Done, "{:?}", job.code);
    assert!(!job.already_off);
    assert!(harness.run_until(5_000, |h| h.node(10).power == PowerState::Off));

    // Every off verb again: nothing to do, nothing written, and the
    // ack is a plain `done`, not "rail cut, no shutdown".
    for command in [
        NodeCommand::off(10).with_opts(opts),
        NodeCommand::force_off(10).with_opts(opts),
        NodeCommand::ForcePowerOff { node: 10 },
        NodeCommand::PowerOff { node: 10 },
    ] {
        let (_, writes_before) = harness.client.transaction_counts();
        let job = harness.do_verb(command.clone(), 1_000);
        let (_, writes_after) = harness.client.transaction_counts();
        assert_eq!(job.outcome, JobOutcome::Done, "{command:?}");
        assert!(job.already_off, "{command:?}");
        assert_eq!(writes_before, writes_after, "{command:?} wrote");

        let mut log = JobLog::new();
        log.note(
            "c-1",
            CommandKind::Off,
            granite_core::Target::Node(10),
            &[granite_core::jobs::SubmittedJob::new(job.id, vec![10])],
            0,
        );
        let reply = log.finish(&job, 1).reply.expect("an ack");
        assert_eq!(reply.result.as_deref(), Some("done"), "{command:?}");
        assert!(!reply.hard_cut, "{command:?}");
    }
    // Still remembered as intended off.
    assert!(harness.run_until(3_000, |h| h.client.intended_off() == [10]));
    assert_eq!(harness.node(10).power, PowerState::Off);
}
