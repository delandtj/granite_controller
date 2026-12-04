//! The scenario file: what the fake hardware does.
//!
//! ```toml
//! [hardware]
//! vin_mv = 12000
//! board_temp_c = 32.5
//! dry_in = [false, false, false, false]
//!
//! [[probes]]
//! rom = "28ff0123456789ab"
//! name = "inlet"
//! temp_c = 41.0
//! ramp_c_per_min = 0.0
//! ```
//!
//! There is no node section: a node is a slot on a plane (controller
//! ADR 0004 decision 2), so what a scenario describes is the planes.
//!
//! A `[[plane]]` section describes one simulated plane on the link
//! (controller ADR 0004 architecture item 3), its units, what is in each
//! slot and the faults to inject as time passes:
//!
//! ```toml
//! [[plane]]
//! address = 0x30
//! units = [0, 1, 2, 3]
//! blink_window_ms = [100, 500]
//!
//! [[plane.slot]]
//! slot = 0
//! module = true
//! module_id = 2815             # the 22k ID entry: a PM-19V-250W
//! load_ma = 1200
//! host_on = true
//! respond = "normal"       # normal | ignores_short_press | ignores_hold
//! blink_period_ms = 0      # non-zero is a sleeping host
//!
//! [[plane.fault]]
//! at_s = 30
//! kind = "unit_unplug"     # see [`FaultKind`]
//! unit = 1
//! ```
//!
//! The transport under those messages is a choice of its own
//! (firmware ADR 0005): the default is the rev D I2C link, and
//!
//! ```toml
//! link = "can"             # i2c | can
//!
//! [can]
//! drop_every = 0           # lose every Nth frame on the bus
//! ```
//!
//! runs them over the fake CAN FD bus instead, which segments and
//! reassembles with `granite_proto::can` and can be told to lose
//! frames.
//!
//! `boot = "7f3a91c2"` fixes the boot id this run reports (controller
//! ADR 0009 component 4); left out, every run and every simulated
//! restart gets a random one, which is what the board does.
//!
//! Everything is optional; the defaults are one plane at 0x30 with its
//! four units populated and a module in every slot (nodes 1-8, every
//! host off), one probe at 40 C and 12 V in.

use std::path::Path;

use plane_logic::drivers::{idadc, ina};

use serde::{Deserialize, Serialize};

/// One DS18B20 on the fake 1-wire bus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProbeScenario {
    /// ROM id, 16 hex digits.
    pub rom: String,
    /// Name the controller should map it to.
    pub name: String,
    /// Starting temperature.
    pub temp_c: f32,
    /// Linear drift, so a rule with a threshold can be made to fire.
    pub ramp_c_per_min: f32,
}

impl Default for ProbeScenario {
    fn default() -> Self {
        ProbeScenario {
            rom: String::from("28ff000000000001"),
            name: String::from("probe 1"),
            temp_c: 40.0,
            ramp_c_per_min: 0.0,
        }
    }
}

/// How the host behind a plane slot answers its PWR button.
///
/// The plane runs the press itself (ADR 0002 decision 6), so what a
/// scenario gets to choose is how stubborn the motherboard is: that is
/// what the escalation ladder of CTRL 0x51 exists for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaneRespond {
    /// A cooperative motherboard: a short press powers on or starts an
    /// ACPI shutdown, a long hold cuts power.
    #[default]
    Normal,
    /// The host ignores a short press: an operating system that will not
    /// shut down. `off` has to escalate to the 5 s hold.
    IgnoresShortPress,
    /// The host survives even the hold: only cutting the rail ends it
    /// (`force_off` with escalate 3).
    IgnoresHold,
}

/// One slot of a simulated plane: what is screwed into it and what the
/// host behind it does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaneSlotScenario {
    /// Wire slot index 0-7 (2 x unit + A/B).
    pub slot: u8,
    /// A module is screwed down, so its ID resistor answers.
    pub module: bool,
    /// The module's 12-bit ID count; the plane maps it to a class
    /// itself (the ID table of docs/pm-interface.md, read through a 10k
    /// pull-up). Full scale (0x0FFF) is an empty slot; the default is
    /// the 22k entry, a PM-19V-250W.
    pub module_id: u16,
    /// What the host draws while its rail is up \[mA\].
    pub load_ma: u32,
    /// The host is running and its power LED is lit.
    pub host_on: bool,
    /// How the host answers its PWR button.
    pub respond: PlaneRespond,
    /// LED blink period while the host is on \[ms\]; 0 is a steady LED,
    /// anything else is a sleeping host.
    pub blink_period_ms: u32,
}

impl Default for PlaneSlotScenario {
    fn default() -> Self {
        PlaneSlotScenario {
            slot: 0,
            module: true,
            // The 22k entry of the ID table: a PM-19V-250W, so a
            // capture shows the class a real module reads.
            module_id: idadc::table_counts(22_000),
            load_ma: 1_000,
            host_on: false,
            respond: PlaneRespond::Normal,
            blink_period_ms: 0,
        }
    }
}

/// A crash record the simulated controller boots with (ADR 0007).
///
/// The board fills this in at boot from the reset reason, the coredump
/// summary and the panic hook's RTC frame; on the host there is nothing
/// to crash, so a scenario states the record instead and the page, the
/// API, the retained topic and the registers can be checked against it:
///
/// ```toml
/// [crash]
/// reason = "panic"          # omitted: no record at all
/// panic = "called `Option::unwrap()` on a `None` value at src/x.rs:9:1"
/// task = "dispatch"
/// pc = 0x42001234
/// uptime_s = 3600
/// count = 3
/// unacked = 2
/// dump = true
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CrashScenario {
    /// Why it restarted. `None` (the field left out) means the
    /// controller has no crash record, which is the normal case.
    pub reason: Option<granite_core::crash::CrashReason>,
    /// The panic hook's message.
    pub panic: Option<String>,
    /// Crashed task.
    pub task: Option<String>,
    /// Program counter at the exception.
    pub pc: u32,
    /// Return address.
    pub ra: u32,
    /// Exception cause.
    pub cause: u32,
    /// Faulting address.
    pub mtval: u32,
    /// Crashed image hash, 16 hex digits.
    pub image_sha: String,
    /// Firmware version that crashed. Empty means the running one.
    pub fw: String,
    /// Uptime before the crash. 0 means "the RTC frame was lost", which
    /// the record reports as null.
    pub uptime_s: u32,
    /// Wall time of the reboot. 0 means SNTP never synced.
    pub boot_unix: u64,
    /// Boot counter value of the boot that recorded it.
    pub boot_count: u32,
    /// A coredump for this crash is in flash.
    pub dump: bool,
    /// Unplanned resets in total. 0 with a reason set counts as one.
    pub count: u32,
    /// Unacknowledged unplanned resets. 0 with a reason set means "as
    /// many as `count`": a record nobody has seen yet.
    pub unacked: u32,
}

impl CrashScenario {
    /// The record the simulated platform serves, for a controller
    /// running `fw`.
    pub fn state(&self, fw: &str) -> granite_core::crash::CrashState {
        use granite_core::crash::{CrashRecord, CrashState};

        let Some(reason) = self.reason else {
            return CrashState::default();
        };
        let mut record = CrashRecord::new(reason);
        record.panic = self.panic.clone();
        record.task = self.task.clone();
        record.pc = self.pc;
        record.ra = self.ra;
        record.cause = self.cause;
        record.mtval = self.mtval;
        record.image_sha = self.image_sha.clone();
        record.fw = if self.fw.is_empty() {
            String::from(fw)
        } else {
            self.fw.clone()
        };
        record.uptime_s = (self.uptime_s > 0).then_some(self.uptime_s);
        record.boot_unix = (self.boot_unix > 0).then_some(self.boot_unix);
        record.boot_count = self.boot_count;
        record.dump = self.dump;
        let mut state = CrashState::default();
        state.record(record);
        state.count = self.count.max(1);
        state.unacked = if self.unacked == 0 {
            state.count
        } else {
            self.unacked.min(state.count)
        };
        state
    }
}

/// What a scheduled plane fault does.
///
/// Each one is a thing that happens to the hardware or to the link, not
/// a command: the plane has to notice it on its own, which is the point
/// of having them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// Nak the next `count` transactions to this plane.
    #[default]
    DropTransactions,
    /// Corrupt one byte of the next `count` answers, so the
    /// controller's CRC check rejects them.
    CorruptAnswer,
    /// The plane resets on its watchdog: VDD held, so the backup
    /// registers and the units' expanders survive.
    Watchdog,
    /// The plane loses its own power: the backup registers go with it,
    /// OFF slots come back ON and STATUS says "intended state lost".
    PowerLoss,
    /// The unit's chain cable comes out: no 3V3 on that unit.
    UnitUnplug,
    /// The unit's expander resets or browns out mid-run, with its 3V3
    /// and everything else on the segment untouched (the PP-48 bench,
    /// 2026-12-01): the part keeps answering with every pin an input,
    /// so the unit's slots come back on and its modules run while the
    /// plane's writes drive nothing.
    ExpanderReset,
    /// The unit's chain cable goes back in.
    UnitReplug,
    /// An overload on the unit's input: its LM5069-2 faults and
    /// retries, and the plane latches the unit off.
    UnitHotSwapLatch,
    /// The overload is gone, so a `unit_reset` can bring the unit back.
    UnitHotSwapClear,
    /// The slot's trip latch is set, as the module's OV_KILL sets it.
    SlotTrip,
    /// The slot's hot-swap drops PGD for one cycle.
    PgdLoss,
    /// The slot's power limit trips: PWR_LIMIT is set to `value`
    /// \[0.1 W\] under the load, which pulls OV_KILL.
    PowerLimitTrip,
    /// The host behind the slot stops (`on`) or resumes (`on = false`)
    /// answering its PWR button.
    IgnorePwr,
    /// The slot's load becomes `value` \[mA\].
    Load,
}

/// One fault and when it fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaneFault {
    /// Simulated time at which it fires \[s\].
    pub at_s: u64,
    /// What happens.
    pub kind: FaultKind,
    /// Slot 0-7, for a slot fault.
    pub slot: u8,
    /// Unit 0-3, for a unit fault.
    pub unit: u8,
    /// How many transactions to drop or corrupt.
    pub count: u32,
    /// The new load \[mA\] for `load`, or the power limit \[0.1 W\] for
    /// `power_limit_trip`.
    pub value: u32,
    /// Set (true) or clear (false) the behaviour; `ignore_pwr` only.
    pub on: bool,
}

impl Default for PlaneFault {
    fn default() -> Self {
        PlaneFault {
            at_s: 0,
            kind: FaultKind::default(),
            slot: 0,
            unit: 0,
            count: 1,
            value: 0,
            on: true,
        }
    }
}

/// Which current monitor a plane's unit boards carry.
///
/// The two parts are pin-compatible and the firmware tells them apart
/// by DEVICE_ID; everything the link reports is in the same units
/// whichever it is, which is what the sim is used to check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
#[value(rename_all = "snake_case")]
pub enum MonitorKind {
    /// INA238 (or INA237): the FD batch 1 units.
    #[default]
    Ina238,
    /// INA228: the FD batch 2 units, pp-48-unit-fd U2 / U52 / U208.
    Ina228,
}

impl MonitorKind {
    /// The driver's kind for this part.
    pub const fn kind(self) -> ina::Kind {
        match self {
            MonitorKind::Ina238 => ina::Kind::Ina238,
            MonitorKind::Ina228 => ina::Kind::Ina228,
        }
    }
}

/// One simulated plane on the link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaneScenario {
    /// Its I2C address, 0x30-0x37 (the straps).
    pub address: u8,
    /// Which chain channels carry a unit board, 0-3.
    pub units: Vec<u8>,
    /// Which current monitor the unit boards carry: the INA238 of the
    /// FD batch 1 units, or the INA228 of batch 2. One plane can only
    /// be told one kind here; a pod that mixes them is a mix of planes.
    pub monitor: MonitorKind,
    /// Blink detection window \[ms\], shortest and longest period. Left
    /// out, the plane keeps its own default (200 / 4000), and every wait
    /// on a host LED is then at least five seconds long.
    pub blink_window_ms: Option<[u16; 2]>,
    /// Per-slot hardware; a slot left out gets the defaults.
    #[serde(rename = "slot")]
    pub slots: Vec<PlaneSlotScenario>,
    /// Faults to inject, with the time they fire.
    #[serde(rename = "fault")]
    pub faults: Vec<PlaneFault>,
}

impl Default for PlaneScenario {
    fn default() -> Self {
        PlaneScenario {
            address: granite_proto::ADDR_BASE,
            units: (0..granite_proto::UNIT_COUNT as u8).collect(),
            monitor: MonitorKind::default(),
            blink_window_ms: None,
            slots: Vec::new(),
            faults: Vec::new(),
        }
    }
}

impl PlaneScenario {
    /// The scenario for one slot, defaults filled in.
    pub fn slot(&self, slot: u8) -> PlaneSlotScenario {
        self.slots
            .iter()
            .find(|s| s.slot == slot)
            .cloned()
            .unwrap_or(PlaneSlotScenario {
                slot,
                ..Default::default()
            })
    }

    /// True while the unit on chain channel `unit` is populated.
    pub fn has_unit(&self, unit: u8) -> bool {
        self.units.contains(&unit)
    }

    /// Drop what cannot be on a plane and sort what is left.
    fn normalise(&mut self) {
        self.units
            .retain(|u| (*u as usize) < granite_proto::UNIT_COUNT);
        self.units.sort_unstable();
        self.units.dedup();
        self.slots
            .retain(|s| (s.slot as usize) < granite_proto::SLOT_COUNT);
        self.slots.sort_by_key(|s| s.slot);
        self.slots.dedup_by_key(|s| s.slot);
        self.faults.sort_by_key(|f| f.at_s);
    }
}

/// Which transport the plane link uses (firmware ADR 0005).
///
/// The default is the rev D I2C bus: the boards that exist. `can` runs
/// the same messages over the fake CAN FD bus of [`crate::can`], which
/// segments and reassembles them with `granite_proto::can` and can be
/// told to lose frames.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
#[value(rename_all = "snake_case")]
pub enum LinkTransport {
    /// The isolated I2C link of rev D (controller ADR 0004 decision 9).
    #[default]
    I2c,
    /// CAN FD (ADR 0005): identifiers, segmentation, EVENT and SYNC.
    Can,
}

/// The CAN FD link, used when `link = "can"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CanScenario {
    /// Drop every Nth frame on the bus; 0 drops nothing. Deterministic,
    /// so a test that needs the retries of ADR 0003 to recover loses the
    /// same frames every run.
    pub drop_every: u32,
}

/// The board-level sensors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HardwareScenario {
    /// Controller input voltage: 12 V from the planes on rev D
    /// (ADR 0004 decision 9).
    pub vin_mv: u32,
    /// TMP1075 reading.
    pub board_temp_c: f32,
    /// The four dry contacts, true = closed.
    pub dry_in: [bool; 4],
    /// Ethernet link.
    pub link_up: bool,
    /// Drift on the input voltage, so the low-voltage rule can be
    /// tested.
    pub vin_ramp_mv_per_min: i32,
}

impl Default for HardwareScenario {
    fn default() -> Self {
        HardwareScenario {
            vin_mv: 12_000,
            board_temp_c: 32.0,
            dry_in: [false; 4],
            link_up: true,
            vin_ramp_mv_per_min: 0,
        }
    }
}

/// The whole file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Scenario {
    /// Device id the simulator claims. Empty means `granite-510000`.
    pub device_id: String,
    /// MAC the simulator reports.
    pub mac: String,
    /// Firmware version the simulator reports.
    pub fw: String,
    /// Per-device recovery token. Empty means a generated one.
    pub recovery_token: String,
    /// The boot id this run reports (ADR 0009 component 4), eight
    /// lower-case hex digits. Empty means a random one per run, which
    /// is what the board does; a fixed value lets a test compare whole
    /// payloads, command ids included.
    pub boot: String,
    /// Board sensors.
    pub hardware: HardwareScenario,
    /// Which transport the planes are reached over (ADR 0005).
    pub link: LinkTransport,
    /// The CAN FD link's knobs, when `link = "can"`.
    pub can: CanScenario,
    /// A crash record the controller boots with (ADR 0007).
    pub crash: CrashScenario,
    /// Probes on the bus.
    pub probes: Vec<ProbeScenario>,
    /// Planes on the link, `[[plane]]` in the file.
    #[serde(rename = "plane")]
    pub planes: Vec<PlaneScenario>,
}

impl Default for Scenario {
    fn default() -> Self {
        Scenario {
            device_id: String::from("granite-510000"),
            mac: String::from("02:00:00:51:00:00"),
            fw: String::from(concat!("sim-", env!("CARGO_PKG_VERSION"))),
            recovery_token: String::new(),
            boot: String::new(),
            hardware: HardwareScenario::default(),
            link: LinkTransport::default(),
            can: CanScenario::default(),
            crash: CrashScenario::default(),
            probes: vec![ProbeScenario::default()],
            // One plane with every unit on the chain and a module in
            // every slot: nodes 1-8 on plane 0, which is what a single
            // frame looks like.
            planes: vec![PlaneScenario::default()],
        }
    }
}

impl Scenario {
    /// Read a scenario file.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path)?;
        let mut scenario: Scenario = toml::from_str(&text)?;
        scenario.normalise();
        Ok(scenario)
    }

    /// Fix the obvious mistakes a file can contain.
    pub fn normalise(&mut self) {
        self.probes.truncate(granite_core::PROBE_SLOTS);
        if self.device_id.trim().is_empty() {
            self.device_id = String::from("granite-510000");
        }
        // Planes are keyed by their address: anything off the strap
        // range cannot exist, and two planes on one address is the
        // wiring mistake ADR 0003 says software cannot resolve.
        self.planes
            .retain(|p| granite_proto::plane_of_address(p.address).is_some());
        self.planes.sort_by_key(|p| p.address);
        self.planes.dedup_by_key(|p| p.address);
        for plane in self.planes.iter_mut() {
            plane.normalise();
        }
    }

    /// The scenario for the plane at `address`, if the file has one.
    pub fn plane(&self, address: u8) -> Option<&PlaneScenario> {
        self.planes.iter().find(|p| p.address == address)
    }

    /// The plane and slot a node id names, and the scenario for that
    /// slot, if the file has the plane (ADR 0004 decision 2:
    /// `id = 8 * (address - 0x30) + slot + 1`).
    pub fn node(&self, node: u8) -> Option<(u8, PlaneSlotScenario)> {
        let (address, slot) = granite_core::plane::node_location(node)?;
        let plane = self.plane(address)?;
        Some((address, plane.slot(slot)))
    }
}
