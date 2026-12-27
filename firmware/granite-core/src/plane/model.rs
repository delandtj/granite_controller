//! The models the client owns: [`Plane`], [`Unit`] and [`Node`].
//!
//! A node is a slot on a plane (ADR 0004 decision 2) and its state has
//! two axes (decision 3): the rail, as the plane's slot status word
//! reports it, and the host, as the plane reads its power LED. The
//! telemetry travels with them.
//!
//! Nothing here talks to the link. The client hands these structs the
//! payload of a block it read and they decode it with `granite_proto`;
//! a record the plane did not send leaves the field as it was, which is
//! what a TLV block asks for (a reader never assumes order and never
//! assumes presence).

use granite_proto::{
    CrossCheck, Energy, ImageState, IndexBitmap, Info, LedMode, LinkErrors, NodeLed, PlaneType,
    PowerMinMax, SLOT_COUNT, SegmentErrors, SequenceState, Slot, SlotStatus, SlotSummary, Status,
    StatusFlags, UNIT_COUNT, Unit as UnitRecord, UnitStatus, UpdateProgress, UpdateState, Version,
};

use crate::NodeId;

use super::node_id;

/// The rail of a node, the power axis of ADR 0004 decision 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PowerState {
    /// OFF is asserted: the rail is down because the controller, the
    /// plane or a fault put it down.
    Off,
    /// PGD: the hot-swap carries the slot.
    On,
    /// Enabled and waiting for PGD.
    Starting,
    /// Tripped, power limit tripped, retry limit reached, or the
    /// unit's own hot-swap latched off.
    Fault,
    /// No module in the slot, or no unit board on that half of the
    /// chain.
    Absent,
    /// The plane is not answering (or has not answered yet).
    #[default]
    Unknown,
}

impl PowerState {
    /// Lowercase wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            PowerState::Off => "off",
            PowerState::On => "on",
            PowerState::Starting => "starting",
            PowerState::Fault => "fault",
            PowerState::Absent => "absent",
            PowerState::Unknown => "unknown",
        }
    }

    /// True when the node exists as far as the plane can tell.
    pub const fn is_present(self) -> bool {
        !matches!(self, PowerState::Absent | PowerState::Unknown)
    }
}

impl core::fmt::Display for PowerState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The motherboard, as the plane reads its power LED: the host axis of
/// ADR 0004 decision 3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostState {
    /// The LED is dark and something else says a node is there: the
    /// slot draws standby power, or the LED was lit earlier on this
    /// rail-on. See [`Node::derive`].
    Off,
    /// The LED is steady.
    On,
    /// The LED blinks: the host sleeps.
    Sleep,
    /// The rail is off, the LED is not trusted, there is no data, or
    /// the LED is dark with nothing to say a node is there at all.
    #[default]
    Unknown,
}

impl HostState {
    /// Lowercase wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            HostState::Off => "off",
            HostState::On => "on",
            HostState::Sleep => "sleep",
            HostState::Unknown => "unknown",
        }
    }
}

impl core::fmt::Display for HostState {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What a slot reports beyond its two states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeTelemetry {
    /// Voltage \[10 mV\].
    pub volts: u16,
    /// Current \[mA\].
    pub amps: u16,
    /// Power \[0.1 W\].
    pub watts: u16,
    /// Power minimum since the plane's last min / max read \[0.1 W\].
    pub watts_min: u16,
    /// Power maximum since the plane's last min / max read \[0.1 W\].
    pub watts_max: u16,
    /// INA238 die temperature \[0.1 C\].
    pub temperature: i16,
    /// Energy since the plane's first boot \[J\].
    pub energy_joules: u64,
    /// The plane boot count the energy figure belongs to: a reader that
    /// sees it change knows the counter restarted.
    pub energy_boot_count: u32,
    /// The plane's module class code (SLOT 0x22): the entry of the ID
    /// table in docs/pm-interface.md, 0 for no module. Carried through
    /// as the plane's own code; nothing here interprets it.
    pub module_class: u8,
    /// The raw module ID reading.
    pub module_id_raw: u16,
    /// Hot-swap retries inside the policy window.
    pub retry_count: u16,
    /// The power limit in force \[0.1 W\], 0 for none.
    pub power_limit: u16,
    /// Blink period of the host LED \[ms\], 0 unless blinking.
    pub led_period_ms: u16,
    /// LED-against-rail cross-checks.
    pub cross: CrossCheck,
    /// The slot's sequence state.
    pub sequence: SequenceState,
}

impl Default for NodeTelemetry {
    /// Nothing measured yet. The wire enums have no `Default` of their
    /// own (a wire value never means "unset"), so this spells them out.
    fn default() -> Self {
        NodeTelemetry {
            volts: 0,
            amps: 0,
            watts: 0,
            watts_min: 0,
            watts_max: 0,
            temperature: 0,
            energy_joules: 0,
            energy_boot_count: 0,
            module_class: 0,
            module_id_raw: 0,
            retry_count: 0,
            power_limit: 0,
            led_period_ms: 0,
            cross: CrossCheck::NONE,
            sequence: SequenceState::Idle,
        }
    }
}

impl NodeTelemetry {
    /// Power in watts, rounded down: what a reader that does not want
    /// deciwatts wants.
    pub const fn watts_whole(&self) -> u16 {
        self.watts / 10
    }
}

/// How long a slot has to read `!ENABLED` with `PGD` before the
/// controller calls it powered while off \[ms\].
///
/// The condition is one status word, so it needs no history to be
/// seen - but a rail does not fall the instant the plane pulls the
/// hot-swap's UVLO, and a `power_off` whose PGD lingers into the next
/// poll must not flash `on` with a fault. A second is longer than any
/// slot's output takes to decay and well inside the second a real
/// occurrence needs noticing in; the plane's own log line waits the
/// same second (`plane_logic::expander_watch`).
pub const POWERED_WHILE_OFF_MS: u64 = 1_000;

/// Default host-detect threshold \[0.1 W\]: the slot power at or above
/// which a dark LED is read as a host that is off.
///
/// The TLP291 on the unit board reads a dark power LED and an
/// unconnected front-panel cable the same way, so a dark LED on its own
/// cannot tell "the host is off" from "there is no host". The module
/// itself idles at about 2 W with nothing behind it (slot telemetry is
/// the INA238 on the module's 48 V input), so 3.0 W is above the idle
/// and below any motherboard's standby draw.
pub const DEFAULT_HOST_DETECT_DW: u16 = 30;

/// What the client holds of a slot's state.
///
/// A slot that was not read says nothing: it is not off, not empty and
/// not free of faults. Whoever asks about the status word goes through
/// here, so that question cannot be skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotReading {
    /// Nothing since the plane was found.
    Unread,
    /// The newest status word, from SUMMARY or from SLOT.
    Read {
        /// When it arrived \[ms\].
        at_ms: u64,
        /// The status word.
        status: SlotStatus,
    },
}

/// One node: a slot on a plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    /// Node id 1-64 (ADR 0004 decision 2).
    pub id: NodeId,
    /// The plane's I2C address.
    pub address: u8,
    /// Slot index on the wire, `2 * unit + (A = 0, B = 1)`.
    pub slot: u8,
    /// The rail.
    pub power: PowerState,
    /// The host.
    pub host: HostState,
    /// The slot status word as it came off the wire.
    pub status: SlotStatus,
    /// How the plane reads the host's LED.
    pub led: LedMode,
    /// Everything measured.
    pub telemetry: NodeTelemetry,
    /// When the 1 Hz summary for this slot last arrived \[ms\].
    pub summary_ms: u64,
    /// When the full SLOT block for this slot last arrived \[ms\].
    pub detail_ms: u64,
    /// The plane reported the retry limit for this slot and set it OFF
    /// (EVENTS kind 6). Sticky until the slot is enabled again, because
    /// no status bit carries it.
    pub retry_limit: bool,
    /// Whether the node has a front-panel cable at all: PWR, RST and
    /// the power LED (`nodes[].front_panel`, ADR 0004 "Nodes without a
    /// front panel"). True unless the configuration says otherwise.
    ///
    /// Pushed by [`super::PlaneClient::set_no_front_panel`] because the
    /// host axis is derived on the poll path. With it `false` the host
    /// axis stays [`HostState::Unknown`] - there is no LED, and standby
    /// power cannot tell a running host from one that is booting - and
    /// the LED cross-checks are dropped from the node's faults
    /// ([`crate::observed::NodeObs::of_node`]).
    pub front_panel: bool,
    /// The LED of this slot has been lit (steady or blinking) since the
    /// rail came up: proof that a node is cabled to it. Sticky while
    /// the rail stays on, so a host that shuts itself down to a standby
    /// draw below the threshold is still `off` and not `unknown`
    /// ([`Node::derive`]).
    pub host_seen: bool,
    /// Since when the slot has read `!ENABLED` with `PGD` \[ms\], or 0
    /// while it does not: the dwell behind
    /// [`powered_while_off`](Self::powered_while_off).
    pub powered_while_off_since_ms: u64,
    /// The plane holds the slot off and its hot-swap has reported power
    /// good for at least [`POWERED_WHILE_OFF_MS`]: the rail is up under
    /// a node that should be cut.
    ///
    /// Kept here rather than derived from the status word alone because
    /// it is the one fault with a dwell: a rail takes a few
    /// milliseconds to decay, so the status word of the poll that
    /// follows a `power_off` can carry `!ENABLED` with `PGD` and mean
    /// nothing by it. Fed by every status word that arrives
    /// ([`Node::track_powered_while_off`]), read by [`Node::derive`]
    /// and by [`crate::observed::NodeObs::of_node`].
    pub powered_while_off: bool,
}

impl Node {
    /// An unknown node at a place on the link.
    pub fn new(address: u8, slot: u8) -> Self {
        Node {
            id: node_id(address, slot).unwrap_or(0),
            address,
            slot,
            power: PowerState::Unknown,
            host: HostState::Unknown,
            status: SlotStatus::NONE,
            led: LedMode::Off,
            telemetry: NodeTelemetry::default(),
            summary_ms: 0,
            detail_ms: 0,
            retry_limit: false,
            front_panel: true,
            host_seen: false,
            powered_while_off_since_ms: 0,
            powered_while_off: false,
        }
    }

    /// The unit board this slot sits on (0-3).
    pub const fn unit(&self) -> u8 {
        self.slot / 2
    }

    /// What the client holds of the slot's state.
    pub fn reading(&self) -> SlotReading {
        match self.summary_ms.max(self.detail_ms) {
            0 => SlotReading::Unread,
            at_ms => SlotReading::Read {
                at_ms,
                status: self.status,
            },
        }
    }

    /// True for a node that exists and should appear in a state
    /// payload: its unit is on the chain and a module answered.
    pub const fn is_present(&self) -> bool {
        self.power.is_present()
    }

    /// True while the plane runs a sequence on this slot.
    pub const fn is_busy(&self) -> bool {
        self.status.contains(SlotStatus::SEQUENCE_RUNNING)
    }

    /// Everything the client cannot know any more once its plane stops
    /// answering.
    fn forget(&mut self) {
        self.power = PowerState::Unknown;
        self.host = HostState::Unknown;
        self.status = SlotStatus::NONE;
        self.host_seen = false;
        self.powered_while_off_since_ms = 0;
        self.powered_while_off = false;
        // Read by nobody since: whoever waits for a reading waits for a
        // new one, and a limit the plane reported may be gone.
        self.summary_ms = 0;
        self.detail_ms = 0;
        self.retry_limit = false;
    }

    /// Age the `!ENABLED` with `PGD` dwell against a status word that
    /// has just arrived, and set
    /// [`powered_while_off`](Self::powered_while_off) once it is
    /// [`POWERED_WHILE_OFF_MS`] old.
    ///
    /// Called from every path that takes a status word, so the dwell is
    /// over wall time and not over a count of blocks: SUMMARY comes at
    /// 1 Hz and a SLOT read lands between two of them whenever a status
    /// bit changed (ADR 0003 decision 5), so counting would fire early
    /// exactly when the plane is busiest.
    fn track_powered_while_off(&mut self, now_ms: u64) {
        let condition = !self.status.contains(SlotStatus::ENABLED)
            && self.status.contains(SlotStatus::PGD);
        if !condition {
            self.powered_while_off_since_ms = 0;
            self.powered_while_off = false;
            return;
        }
        if self.powered_while_off_since_ms == 0 {
            // The first status word that shows it. A plane whose clock
            // reads 0 here is one tick old; it gets one tick of grace.
            self.powered_while_off_since_ms = now_ms.max(1);
        }
        self.powered_while_off =
            now_ms.saturating_sub(self.powered_while_off_since_ms) >= POWERED_WHILE_OFF_MS;
    }

    /// Recompute both axes from the status word, the LED, the slot power
    /// and whether the unit is there.
    ///
    /// `host_detect_dw` is the configured host-detect threshold
    /// \[0.1 W\] (`nodes.host_detect_w`): with the rail on and the LED
    /// dark, the host is `off` only when the slot draws at least that
    /// much, because the opto reads an unconnected front-panel cable
    /// exactly like a dark LED. `0` turns the test off and lets the LED
    /// decide alone, which is what the controller did before.
    ///
    /// Instead of a numeric hysteresis band the sticky
    /// [`host_seen`](Self::host_seen) flag carries the evidence: a lit
    /// or blinking LED proves a node is cabled to the slot, and from
    /// then until the rail goes down a dark LED means `off` whatever
    /// the slot draws. That keeps a host that shut itself down to a
    /// standby draw near the threshold from flapping, and it costs one
    /// bool instead of a second threshold.
    fn derive(&mut self, unit_present: bool, unit_latched_off: bool, host_detect_dw: u16) {
        self.power = if !unit_present || !self.status.contains(SlotStatus::PRESENT) {
            PowerState::Absent
        } else if unit_latched_off
            || self.retry_limit
            || self
                .status
                .intersects(SlotStatus::TRIPPED | SlotStatus::POWER_LIMIT_TRIPPED)
        {
            PowerState::Fault
        } else if !self.status.contains(SlotStatus::ENABLED) {
            // A slot the plane holds off whose hot-swap has been
            // reporting power good for a second is not `off`, whatever
            // the plane means to be doing: the rail is up and the node
            // is running on it. The bench saw it on 2026-12-01 - a unit
            // expander that reset mid-run drives nothing, so the OFF
            // line falls to its pull-down - and the honest answer is
            // the one an operator can act on, with `powered_while_off`
            // beside it in the faults
            // ([`crate::observed::NodeFaultsObs`]). The dwell is what
            // keeps a rail that is still decaying out of it
            // ([`Node::track_powered_while_off`]).
            if self.powered_while_off {
                PowerState::On
            } else {
                PowerState::Off
            }
        } else if self.status.contains(SlotStatus::PGD) {
            PowerState::On
        } else {
            PowerState::Starting
        };
        // The ADR is explicit: with the rail down the LED says nothing,
        // so the host axis is `unknown` rather than `off`. The LED
        // evidence only lives as long as the rail does.
        if self.power != PowerState::On {
            self.host_seen = false;
        }
        if matches!(self.led, LedMode::On | LedMode::Blinking) && self.power == PowerState::On {
            self.host_seen = true;
        }
        // No front panel at all: there is no LED to read and standby
        // power cannot tell a running host from one that is booting, so
        // the host axis says nothing (ADR 0004, "Nodes without a front
        // panel").
        if !self.front_panel {
            self.host_seen = false;
            self.host = HostState::Unknown;
            return;
        }
        // A dark LED is "off" only with evidence that a node is there:
        // the LED was lit earlier on this rail-on, or the slot draws at
        // least the host-detect threshold. Without it the opto cannot
        // tell an unconnected front panel from a dark LED, and the
        // honest answer is `unknown`.
        let dark_means_off =
            host_detect_dw == 0 || self.host_seen || self.telemetry.watts >= host_detect_dw;
        self.host = match (self.power, self.led) {
            (PowerState::On, LedMode::Off) if dark_means_off => HostState::Off,
            (PowerState::On, LedMode::On) => HostState::On,
            (PowerState::On, LedMode::Blinking) => HostState::Sleep,
            _ => HostState::Unknown,
        };
    }

    /// Take a SUMMARY record.
    fn apply_summary(&mut self, now_ms: u64, record: &SlotSummary) {
        self.status = record.status;
        self.led = record.led;
        self.telemetry.volts = record.volts;
        self.telemetry.amps = record.amps;
        self.telemetry.watts = record.watts;
        self.summary_ms = now_ms;
        if record.status.contains(SlotStatus::ENABLED) {
            self.retry_limit = false;
        }
        self.track_powered_while_off(now_ms);
    }

    /// Take the records of a SLOT block.
    fn apply_slot(&mut self, now_ms: u64, payload: &[u8]) {
        for record in Slot::records(payload).flatten() {
            match record {
                Slot::Status(s) => {
                    self.status = s;
                    if s.contains(SlotStatus::ENABLED) {
                        self.retry_limit = false;
                    }
                }
                Slot::RetryCount(n) => self.telemetry.retry_count = n,
                Slot::ModuleClass(c) => self.telemetry.module_class = c,
                Slot::ModuleIdRaw(v) => self.telemetry.module_id_raw = v,
                Slot::Volts(v) => self.telemetry.volts = v,
                Slot::Amps(v) => self.telemetry.amps = v,
                Slot::Watts(v) => self.telemetry.watts = v,
                Slot::PowerMinMax(PowerMinMax { min, max }) => {
                    self.telemetry.watts_min = min;
                    self.telemetry.watts_max = max;
                }
                Slot::Temperature(t) => self.telemetry.temperature = t,
                Slot::Energy(Energy { joules, boot_count }) => {
                    self.telemetry.energy_joules = joules;
                    self.telemetry.energy_boot_count = boot_count;
                }
                Slot::NodeLed(NodeLed { mode, period_ms }) => {
                    self.led = mode;
                    self.telemetry.led_period_ms = period_ms;
                }
                Slot::CrossCheck(c) => self.telemetry.cross = c,
                Slot::SequenceState(s) => self.telemetry.sequence = s,
                Slot::PowerLimit(p) => self.telemetry.power_limit = p,
            }
        }
        self.detail_ms = now_ms;
        self.track_powered_while_off(now_ms);
    }
}

/// One unit board of a chained plane (ADR 0005), index 0-3.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unit {
    /// Unit index 0-3.
    pub index: u8,
    /// The unit status word as it came off the wire.
    pub status: UnitStatus,
    /// Input voltage \[10 mV\].
    pub volts: u16,
    /// Input current \[mA\].
    pub amps: u16,
    /// Input power \[0.1 W\].
    pub watts: u16,
    /// Input INA238 die temperature \[0.1 C\].
    pub temperature: i16,
    /// I2C errors on this unit's segment.
    pub segment_errors: u16,
    /// How often the unit stopped answering.
    pub times_lost: u16,
    /// When the UNIT block for it last arrived \[ms\].
    pub updated_ms: u64,
}

impl Unit {
    /// An unknown unit at an index.
    pub const fn new(index: u8) -> Self {
        Unit {
            index,
            status: UnitStatus::NONE,
            volts: 0,
            amps: 0,
            watts: 0,
            temperature: 0,
            segment_errors: 0,
            times_lost: 0,
            updated_ms: 0,
        }
    }

    /// True when the unit answers on the chain.
    pub const fn is_present(&self) -> bool {
        self.status.contains(UnitStatus::PRESENT)
    }

    /// True when the unit's own hot-swap latched off: every node on it
    /// is in fault until [`super::PlaneCommand::UnitReset`].
    pub const fn is_latched_off(&self) -> bool {
        self.status.contains(UnitStatus::HOT_SWAP_LATCHED_OFF)
    }

    /// Take the records of a UNIT block.
    fn apply(&mut self, now_ms: u64, payload: &[u8]) {
        for record in UnitRecord::records(payload).flatten() {
            match record {
                UnitRecord::Status(s) => self.status = s,
                UnitRecord::InputVolts(v) => self.volts = v,
                UnitRecord::InputAmps(v) => self.amps = v,
                UnitRecord::InputWatts(v) => self.watts = v,
                UnitRecord::InputTemperature(t) => self.temperature = t,
                UnitRecord::SegmentErrors(n) => self.segment_errors = n,
                UnitRecord::TimesLost(n) => self.times_lost = n,
            }
        }
        self.updated_ms = now_ms;
    }
}

/// What an INFO read told the client that it did not know before.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InfoChange {
    /// The boot count changed: the plane rebooted (or this is the first
    /// INFO of a plane the client has just found).
    pub rebooted: bool,
    /// The config hash changed.
    pub config_hash: bool,
    /// The image state changed.
    pub image_state: bool,
    /// The units-present bitmap changed.
    pub units: bool,
}

impl InfoChange {
    /// True when anything at all changed.
    pub const fn any(&self) -> bool {
        self.rebooted || self.config_hash || self.image_state || self.units
    }
}

/// One plane and everything on it.
#[derive(Debug, Clone)]
pub struct Plane {
    /// I2C address, 0x30-0x37.
    pub address: u8,
    /// Plane number, 0-7 (the address minus 0x30).
    pub number: u8,
    /// Protocol format version the plane speaks (INFO 0x01).
    pub format_version: u8,
    /// What kind of plane it is, once INFO has been read.
    pub plane_type: Option<PlaneType>,
    /// Slots it has (8 on the chained plane).
    pub slot_capacity: u8,
    /// Firmware version.
    pub firmware: Version,
    /// Bootloader version.
    pub bootloader: Version,
    /// Serial: a hash of the STM32 UID.
    pub serial: u32,
    /// What the plane can do.
    pub capabilities: granite_proto::Capabilities,
    /// Units present, bit n = unit n.
    pub units_present: IndexBitmap,
    /// Boot count.
    pub boot_count: u32,
    /// The hash of the config set the plane has stored.
    pub config_hash: u32,
    /// The state of the running image.
    pub image_state: ImageState,
    /// The plane flags of the last STATUS read.
    pub flags: StatusFlags,
    /// Core input voltage \[10 mV\].
    pub core_volts: u16,
    /// Core (MCU) temperature \[0.1 C\], `None` when the plane sends no
    /// reading (STATUS 0x11 absent): an uncalibrated part or a sensor
    /// that stopped answering, which is not 0 C.
    pub core_temperature: Option<i16>,
    /// Uptime \[s\].
    pub uptime_s: u32,
    /// The next event sequence number the plane will use.
    pub event_head: u16,
    /// What the plane is doing with a firmware image.
    pub update: UpdateProgress,
    /// Frames the plane dropped on the link (its own counters).
    pub link_errors: LinkErrors,
    /// I2C errors on the plane's segment bus, per channel.
    pub segment_errors: SegmentErrors,
    /// The plane's own reset cause code.
    pub last_reset_cause: u8,
    /// The four unit boards.
    pub units: [Unit; UNIT_COUNT],
    /// The eight slots, as nodes.
    pub nodes: [Node; SLOT_COUNT],
    /// When INFO last arrived \[ms\].
    pub info_ms: u64,
    /// When STATUS last arrived \[ms\].
    pub status_ms: u64,
    /// The host-detect threshold the host axis is derived with
    /// \[0.1 W\], from `nodes.host_detect_w`. The firmware pushes it
    /// with [`super::PlaneClient::set_host_detect_dw`]; nothing here
    /// reads the config.
    pub host_detect_dw: u16,
}

impl Plane {
    /// A plane the client has just found, with nothing read yet.
    pub fn new(address: u8) -> Self {
        Plane {
            address,
            number: address.saturating_sub(granite_proto::ADDR_BASE),
            format_version: 0,
            plane_type: None,
            slot_capacity: 0,
            firmware: Version::new(0, 0, 0),
            bootloader: Version::new(0, 0, 0),
            serial: 0,
            capabilities: granite_proto::Capabilities::NONE,
            units_present: IndexBitmap::NONE,
            boot_count: 0,
            config_hash: 0,
            image_state: ImageState::Confirmed,
            flags: StatusFlags::NONE,
            core_volts: 0,
            core_temperature: None,
            uptime_s: 0,
            event_head: 0,
            update: UpdateProgress::new(UpdateState::Idle, 0),
            link_errors: LinkErrors::default(),
            segment_errors: SegmentErrors::default(),
            last_reset_cause: 0,
            units: core::array::from_fn(|i| Unit::new(i as u8)),
            nodes: core::array::from_fn(|i| Node::new(address, i as u8)),
            info_ms: 0,
            status_ms: 0,
            host_detect_dw: DEFAULT_HOST_DETECT_DW,
        }
    }

    /// The node in `slot`, if that is a slot.
    pub fn node(&self, slot: u8) -> Option<&Node> {
        self.nodes.get(slot as usize)
    }

    /// Every node whose unit is on the chain and whose slot holds a
    /// module.
    pub fn present_nodes(&self) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(|n| n.is_present())
    }

    /// Every unit on the chain.
    pub fn present_units(&self) -> impl Iterator<Item = &Unit> {
        self.units.iter().filter(|u| u.is_present())
    }

    /// True while the plane runs a sequence on any slot.
    pub const fn sequence_running(&self) -> bool {
        self.flags.contains(StatusFlags::SEQUENCE_RUNNING)
    }

    /// True while the plane holds unacknowledged events.
    pub const fn events_pending(&self) -> bool {
        self.flags.contains(StatusFlags::EVENTS_PENDING)
    }

    /// True while the plane says its intended state is gone: the core
    /// lost power, OFF slots came back ON, and the controller has to
    /// put them back (ADR 0004, "What an Expert Would Ask").
    pub const fn intended_state_lost(&self) -> bool {
        self.flags.contains(StatusFlags::INTENDED_STATE_LOST)
    }

    /// Take the records of an INFO block and say what changed.
    pub fn apply_info(&mut self, now_ms: u64, payload: &[u8]) -> InfoChange {
        let before = (
            self.boot_count,
            self.config_hash,
            self.image_state,
            self.units_present.bits(),
        );
        let first = self.info_ms == 0;
        for record in Info::records(payload).flatten() {
            match record {
                Info::FormatVersion(v) => self.format_version = v,
                Info::PlaneType(t) => self.plane_type = Some(t),
                Info::SlotCapacity(n) => self.slot_capacity = n,
                Info::FirmwareVersion(v) => self.firmware = v,
                Info::Serial(s) => self.serial = s,
                Info::Capabilities(c) => self.capabilities = c,
                Info::UnitsPresent(m) => self.units_present = m,
                Info::BootCount(n) => self.boot_count = n,
                Info::ConfigHash(h) => self.config_hash = h,
                Info::ImageState(s) => self.image_state = s,
                Info::BootloaderVersion(v) => self.bootloader = v,
            }
        }
        self.info_ms = now_ms;
        InfoChange {
            rebooted: !first && self.boot_count != before.0,
            config_hash: self.config_hash != before.1,
            image_state: self.image_state != before.2,
            units: self.units_present.bits() != before.3,
        }
    }

    /// Take the records of a STATUS block.
    ///
    /// The command results travel in the same block; the client reads
    /// them straight off the payload ([`granite_proto::Status`]) rather
    /// than through the model, so nothing is copied twice.
    pub fn apply_status(&mut self, now_ms: u64, payload: &[u8]) {
        // The block is one snapshot, so a value whose tag is not in it
        // has no reading *now*: the core temperature goes back to
        // unknown rather than keeping what the plane said before it
        // rebooted onto firmware with no sensor.
        self.core_temperature = None;
        for record in Status::records(payload).flatten() {
            match record {
                Status::CoreInputVoltage(v) => self.core_volts = v,
                Status::CoreTemperature(t) => self.core_temperature = Some(t),
                Status::Uptime(s) => self.uptime_s = s,
                Status::Flags(f) => self.flags = f,
                Status::CommandResult(_) => {}
                Status::EventHead(seq) => self.event_head = seq,
                Status::UpdateProgress(p) => self.update = p,
                Status::LinkErrors(e) => self.link_errors = e,
                Status::SegmentErrors(e) => self.segment_errors = e,
                Status::LastResetCause(c) => self.last_reset_cause = c,
                // STATUS 0x1D, only sent by a plane on the CAN FD link
                // (ADR 0005 decision 8). The controller keeps its own
                // CAN counters; taking the plane's into the observed
                // model belongs with the FD controller work, not here.
                Status::CanErrors(_) => {}
            }
        }
        self.status_ms = now_ms;
    }

    /// Take a SUMMARY block: one record per slot of every present unit.
    ///
    /// Returns the slots whose status word changed, as a bitmap: those
    /// are the ones ADR 0003 decision 5 wants a full SLOT read of at
    /// once rather than at the next 10 s sweep.
    pub fn apply_summary(&mut self, now_ms: u64, payload: &[u8]) -> IndexBitmap {
        let mut changed = IndexBitmap::NONE;
        for record in SlotSummary::records(payload).flatten() {
            let Some(node) = self.nodes.get_mut(record.slot as usize) else {
                continue;
            };
            let before = (node.status, node.led);
            node.apply_summary(now_ms, &record);
            if before != (node.status, node.led) {
                changed = changed.plus(record.slot);
            }
        }
        self.derive_states();
        changed
    }

    /// Take a SLOT block for `slot`.
    pub fn apply_slot(&mut self, now_ms: u64, slot: u8, payload: &[u8]) {
        if let Some(node) = self.nodes.get_mut(slot as usize) {
            node.apply_slot(now_ms, payload);
        }
        self.derive_states();
    }

    /// Take a UNIT block for `unit`.
    pub fn apply_unit(&mut self, now_ms: u64, unit: u8, payload: &[u8]) {
        if let Some(model) = self.units.get_mut(unit as usize) {
            model.apply(now_ms, payload);
        }
        self.derive_states();
    }

    /// Mark a slot as having reached its retry limit (EVENTS kind 6):
    /// the plane set it OFF and no status bit says why.
    pub fn note_retry_limit(&mut self, slot: u8) {
        if let Some(node) = self.nodes.get_mut(slot as usize) {
            node.retry_limit = true;
        }
        self.derive_states();
    }

    /// Say which of this plane's slots have no front-panel cable, as a
    /// bitmap of slot indices, and derive the states again. True when
    /// something changed.
    ///
    /// The configuration decides this, not the plane: the flag only ever
    /// arrives through [`super::PlaneClient::set_no_front_panel`].
    pub fn set_no_front_panel(&mut self, slots: IndexBitmap) -> bool {
        let mut changed = false;
        for node in &mut self.nodes {
            let front_panel = !slots.has(node.slot);
            if node.front_panel != front_panel {
                node.front_panel = front_panel;
                changed = true;
            }
        }
        if changed {
            self.derive_states();
        }
        changed
    }

    /// Recompute every node's two axes.
    pub fn derive_states(&mut self) {
        for node in &mut self.nodes {
            let unit = &self.units[(node.slot / 2) as usize];
            // A unit the plane has never read is "present" as far as
            // INFO's bitmap goes: the UNIT block may not have arrived
            // yet, and an absent-looking node would flap.
            let present = if unit.updated_ms == 0 {
                self.units_present.has(node.slot / 2)
            } else {
                unit.is_present()
            };
            let latched = unit.is_latched_off();
            node.derive(present, latched, self.host_detect_dw);
        }
    }

    /// Everything the client cannot know any more once the plane stops
    /// answering: both axes of every node go `unknown`, the identity
    /// and the last telemetry stay for a reader to look at.
    pub fn forget_states(&mut self) {
        self.flags = StatusFlags::NONE;
        self.status_ms = 0;
        for node in &mut self.nodes {
            node.forget();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use granite_proto::{MAX_PAYLOAD, RecordWriter};

    /// A payload of records, as a block read would give it.
    fn payload<F: FnOnce(&mut RecordWriter)>(f: F) -> alloc::vec::Vec<u8> {
        let mut buf = [0u8; MAX_PAYLOAD];
        let mut w = RecordWriter::new(&mut buf);
        f(&mut w);
        w.payload().to_vec()
    }

    #[test]
    fn info_reports_what_changed() {
        let mut plane = Plane::new(0x31);
        let first = plane.apply_info(
            1_000,
            &payload(|w| {
                let _ = Info::BootCount(1).encode(w);
                let _ = Info::ConfigHash(0xAABB).encode(w);
                let _ = Info::FirmwareVersion(Version::new(0, 1, 0)).encode(w);
                let _ = Info::UnitsPresent(IndexBitmap::I0).encode(w);
            }),
        );
        assert!(!first.rebooted, "the first INFO is not a reboot");
        assert_eq!(plane.firmware, Version::new(0, 1, 0));

        let again = plane.apply_info(
            2_000,
            &payload(|w| {
                let _ = Info::BootCount(2).encode(w);
                let _ = Info::ConfigHash(0xAABB).encode(w);
            }),
        );
        assert!(again.rebooted && !again.config_hash);
        assert_eq!(plane.boot_count, 2);
    }

    #[test]
    fn the_two_axes_follow_the_status_word() {
        let mut plane = Plane::new(0x30);
        plane.units_present = IndexBitmap::I0;
        plane.apply_unit(
            0,
            0,
            &payload(|w| {
                let _ =
                    UnitRecord::Status(UnitStatus::PRESENT | UnitStatus::HOT_SWAP_PGD).encode(w);
            }),
        );

        let on = SlotStatus::PRESENT | SlotStatus::ENABLED | SlotStatus::PGD;
        let changed = plane.apply_summary(
            100,
            &payload(|w| {
                let _ = SlotSummary {
                    slot: 0,
                    status: on,
                    volts: 4_800,
                    amps: 1_000,
                    watts: 480,
                    led: LedMode::On,
                }
                .encode(w);
                let _ = SlotSummary {
                    slot: 1,
                    status: SlotStatus::PRESENT,
                    volts: 0,
                    amps: 0,
                    watts: 0,
                    led: LedMode::Off,
                }
                .encode(w);
            }),
        );
        assert_eq!(changed.bits(), 0b11, "both slots are new");
        assert_eq!(plane.nodes[0].power, PowerState::On);
        assert_eq!(plane.nodes[0].host, HostState::On);
        assert_eq!(plane.nodes[0].id, 1);
        // Rail off: the LED cannot speak for the host (ADR 0004
        // decision 3).
        assert_eq!(plane.nodes[1].power, PowerState::Off);
        assert_eq!(plane.nodes[1].host, HostState::Unknown);
        // No module, and no unit on the other half of the chain.
        assert_eq!(plane.nodes[2].power, PowerState::Absent);
        assert_eq!(plane.present_nodes().count(), 2);

        // A tripped power limit is a fault whatever the rail says.
        plane.apply_slot(
            200,
            0,
            &payload(|w| {
                let _ =
                    Slot::Status(SlotStatus::PRESENT | SlotStatus::POWER_LIMIT_TRIPPED).encode(w);
                let _ = Slot::Energy(Energy {
                    joules: 4_200,
                    boot_count: 3,
                })
                .encode(w);
            }),
        );
        assert_eq!(plane.nodes[0].power, PowerState::Fault);
        assert_eq!(plane.nodes[0].telemetry.energy_joules, 4_200);
        assert_eq!(plane.nodes[0].telemetry.energy_boot_count, 3);

        // And a plane that stops answering knows nothing about either
        // axis, while the identity stays.
        plane.forget_states();
        assert_eq!(plane.nodes[0].power, PowerState::Unknown);
        assert_eq!(plane.nodes[0].id, 1);
    }

    /// A plane that went away and came back starts over: what it said
    /// before is not a reading of now, and the retry limit it reported
    /// may be long gone.
    #[test]
    fn a_plane_that_was_lost_has_nothing_read() {
        let mut plane = plane_with_unit_0();
        plane.apply_status(90, &[]);
        plane.apply_summary(
            100,
            &payload(|w| {
                let _ = SlotSummary {
                    slot: 0,
                    status: SlotStatus::PRESENT,
                    volts: 4_800,
                    amps: 0,
                    watts: 0,
                    led: LedMode::Off,
                }
                .encode(w);
            }),
        );
        plane.note_retry_limit(0);
        assert_eq!(plane.nodes[0].power, PowerState::Fault);
        assert_eq!(
            plane.nodes[0].reading(),
            SlotReading::Read {
                at_ms: 100,
                status: SlotStatus::PRESENT
            }
        );
        assert_eq!(plane.nodes[1].reading(), SlotReading::Unread);

        plane.forget_states();
        assert_eq!(plane.nodes[0].reading(), SlotReading::Unread);
        assert!(!plane.nodes[0].retry_limit);
        assert_eq!(plane.status_ms, 0);
        assert_eq!(plane.nodes[0].telemetry.volts, 4_800, "for a reader");
    }

    #[test]
    fn a_latched_unit_faults_both_its_nodes() {
        let mut plane = Plane::new(0x30);
        plane.units_present = IndexBitmap::I0;
        plane.apply_unit(
            0,
            0,
            &payload(|w| {
                let _ = UnitRecord::Status(UnitStatus::PRESENT | UnitStatus::HOT_SWAP_LATCHED_OFF)
                    .encode(w);
            }),
        );
        plane.apply_summary(
            10,
            &payload(|w| {
                for slot in 0..2u8 {
                    let _ = SlotSummary {
                        slot,
                        status: SlotStatus::PRESENT | SlotStatus::ENABLED,
                        volts: 0,
                        amps: 0,
                        watts: 0,
                        led: LedMode::Off,
                    }
                    .encode(w);
                }
            }),
        );
        assert_eq!(plane.nodes[0].power, PowerState::Fault);
        assert_eq!(plane.nodes[1].power, PowerState::Fault);
    }

    /// A plane with unit 0 on the chain, ready to take slot summaries.
    fn plane_with_unit_0() -> Plane {
        let mut plane = Plane::new(0x30);
        plane.units_present = IndexBitmap::I0;
        plane.apply_unit(
            0,
            0,
            &payload(|w| {
                let _ =
                    UnitRecord::Status(UnitStatus::PRESENT | UnitStatus::HOT_SWAP_PGD).encode(w);
            }),
        );
        plane
    }

    /// One SUMMARY for slot 0 with the rail up, `watts` \[0.1 W\] on the
    /// slot's INA238 and `led` on the opto.
    fn summary_slot_0(plane: &mut Plane, now_ms: u64, watts: u16, led: LedMode) {
        plane.apply_summary(
            now_ms,
            &payload(|w| {
                let _ = SlotSummary {
                    slot: 0,
                    status: SlotStatus::PRESENT | SlotStatus::ENABLED | SlotStatus::PGD,
                    volts: 4_800,
                    amps: watts,
                    watts,
                    led,
                }
                .encode(w);
            }),
        );
    }

    /// The bench case the host axis was wrong about: a -B module with no
    /// node behind it reads "LED dark" exactly like a host that is off,
    /// because the TLP291 sees an unconnected front-panel cable the
    /// same way. Only the standby power tells them apart.
    #[test]
    fn a_dark_led_needs_standby_power_to_mean_off() {
        let mut plane = plane_with_unit_0();
        assert_eq!(plane.host_detect_dw, DEFAULT_HOST_DETECT_DW);

        // No node: the module's own 2 W idle, LED dark.
        summary_slot_0(&mut plane, 100, 20, LedMode::Off);
        assert_eq!(plane.nodes[0].power, PowerState::On);
        assert_eq!(
            plane.nodes[0].host,
            HostState::Unknown,
            "2 W is the module idling with nothing behind it"
        );

        // A node in standby draws more than the module alone.
        summary_slot_0(&mut plane, 200, 40, LedMode::Off);
        assert_eq!(
            plane.nodes[0].host,
            HostState::Off,
            "4 W is a node that is off, not an empty slot"
        );
    }

    /// A lit LED is proof of a node whatever the slot draws, and the
    /// proof lasts as long as the rail does.
    #[test]
    fn a_lit_led_is_proof_of_a_node() {
        let mut plane = plane_with_unit_0();

        // Nothing measured yet and the LED is steady: `on`.
        summary_slot_0(&mut plane, 100, 0, LedMode::On);
        assert_eq!(plane.nodes[0].host, HostState::On);
        assert!(plane.nodes[0].host_seen);

        // Blinking is `sleep`, at any power.
        summary_slot_0(&mut plane, 200, 10, LedMode::Blinking);
        assert_eq!(plane.nodes[0].host, HostState::Sleep);

        // The host shuts itself down: the LED goes dark and the slot
        // falls back to little more than the module's idle. The LED
        // said a node is there, so this is `off` and not `unknown`.
        summary_slot_0(&mut plane, 300, 22, LedMode::Off);
        assert_eq!(plane.nodes[0].host, HostState::Off);

        // The rail goes down and comes back with nothing behind it: the
        // evidence went with the rail.
        plane.apply_summary(
            400,
            &payload(|w| {
                let _ = SlotSummary {
                    slot: 0,
                    status: SlotStatus::PRESENT,
                    volts: 0,
                    amps: 0,
                    watts: 0,
                    led: LedMode::Off,
                }
                .encode(w);
            }),
        );
        assert_eq!(plane.nodes[0].power, PowerState::Off);
        assert_eq!(
            plane.nodes[0].host,
            HostState::Unknown,
            "with the rail down the LED says nothing (ADR 0004 decision 3)"
        );
        assert!(!plane.nodes[0].host_seen);
        summary_slot_0(&mut plane, 500, 20, LedMode::Off);
        assert_eq!(plane.nodes[0].host, HostState::Unknown);
    }

    /// A node with no front panel has no LED to read, so the host axis
    /// says nothing whatever the opto and the slot power do (ADR 0004,
    /// "Nodes without a front panel"). The power axis is untouched.
    #[test]
    fn without_a_front_panel_the_host_axis_is_always_unknown() {
        let mut plane = plane_with_unit_0();
        assert!(plane.nodes[0].front_panel, "the default");
        assert!(
            plane.set_no_front_panel(IndexBitmap::I0),
            "slot 0 lost its front panel"
        );
        assert!(!plane.nodes[0].front_panel);
        assert!(plane.nodes[1].front_panel, "only the slot named");
        assert!(
            !plane.set_no_front_panel(IndexBitmap::I0),
            "the same mask changes nothing"
        );

        // A host that would read `off` on standby power, and one whose
        // opto is lit: both `unknown`.
        summary_slot_0(&mut plane, 100, 400, LedMode::Off);
        assert_eq!(plane.nodes[0].power, PowerState::On, "the rail is the rail");
        assert_eq!(plane.nodes[0].host, HostState::Unknown);
        summary_slot_0(&mut plane, 200, 400, LedMode::On);
        assert_eq!(plane.nodes[0].host, HostState::Unknown);
        assert!(!plane.nodes[0].host_seen, "no LED evidence is kept");

        // Give it back a front panel and the LED speaks again.
        plane.set_no_front_panel(IndexBitmap::NONE);
        summary_slot_0(&mut plane, 300, 400, LedMode::On);
        assert_eq!(plane.nodes[0].host, HostState::On);
    }

    /// A threshold of 0 is the old behaviour: the LED decides alone.
    #[test]
    fn a_zero_threshold_lets_the_led_decide_alone() {
        let mut plane = plane_with_unit_0();
        plane.host_detect_dw = 0;
        summary_slot_0(&mut plane, 100, 20, LedMode::Off);
        assert_eq!(plane.nodes[0].host, HostState::Off);
        summary_slot_0(&mut plane, 200, 0, LedMode::Off);
        assert_eq!(plane.nodes[0].host, HostState::Off);
    }

    /// One SUMMARY for slot 0 with a status word of the test's own.
    fn summary_status(plane: &mut Plane, now_ms: u64, status: SlotStatus) {
        plane.apply_summary(
            now_ms,
            &payload(|w| {
                let _ = SlotSummary {
                    slot: 0,
                    status,
                    volts: 4_800,
                    amps: 42,
                    watts: 20,
                    led: LedMode::Off,
                }
                .encode(w);
            }),
        );
    }

    /// The faults of slot 0 as every surface reads them.
    fn faults_of_slot_0(plane: &Plane) -> crate::observed::NodeFaultsObs {
        crate::observed::NodeObs::of_node(&plane.nodes[0], &plane.units[0]).faults
    }

    /// The bench case of 2026-12-01: a unit expander that reset mid-run
    /// drives nothing, so a slot the plane holds off has its rail back
    /// and the status word says `!ENABLED` with `PGD`. Reporting that
    /// as `off` is the one answer an operator cannot act on.
    #[test]
    fn a_rail_that_stays_up_is_never_off() {
        let mut plane = plane_with_unit_0();

        // Off as it should be: no PGD, no fault.
        summary_status(&mut plane, 100, SlotStatus::PRESENT);
        assert_eq!(plane.nodes[0].power, PowerState::Off);
        assert!(!faults_of_slot_0(&plane).any());

        // Off, and the hot-swap reports power good. The first status
        // word that shows it starts the dwell and nothing else.
        let powered = SlotStatus::PRESENT | SlotStatus::PGD;
        summary_status(&mut plane, 1_100, powered);
        assert_eq!(plane.nodes[0].power, PowerState::Off, "still inside the dwell");
        assert!(!faults_of_slot_0(&plane).powered_while_off);

        // A second of it, and the rail is reported for what it is.
        summary_status(&mut plane, 1_100 + POWERED_WHILE_OFF_MS, powered);
        assert_eq!(plane.nodes[0].power, PowerState::On);
        let faults = faults_of_slot_0(&plane);
        assert!(faults.powered_while_off);
        assert!(faults.any());
        assert_eq!(
            faults.bits(),
            crate::modbus_map::node_fault_bits::POWERED_WHILE_OFF
        );

        // A trip still wins: the latch is why the rail is where it is.
        summary_status(
            &mut plane,
            4_000,
            SlotStatus::PRESENT | SlotStatus::PGD | SlotStatus::TRIPPED,
        );
        assert_eq!(plane.nodes[0].power, PowerState::Fault);
    }

    /// A `power_off` whose rail has not finished decaying by the next
    /// poll: the plane sends `!ENABLED` with `PGD` and means nothing by
    /// it. The node stays `off` and no fault is published, however the
    /// SUMMARY and SLOT reads interleave.
    #[test]
    fn a_rail_that_is_still_decaying_is_off_with_no_fault() {
        let mut plane = plane_with_unit_0();
        summary_status(
            &mut plane,
            1_000,
            SlotStatus::PRESENT | SlotStatus::ENABLED | SlotStatus::PGD,
        );
        assert_eq!(plane.nodes[0].power, PowerState::On);

        // The cut: the plane's own poll 50 ms later still reads PGD,
        // and a SLOT read follows it at once because a status bit
        // changed (ADR 0003 decision 5).
        summary_status(&mut plane, 1_050, SlotStatus::PRESENT | SlotStatus::PGD);
        assert_eq!(plane.nodes[0].power, PowerState::Off);
        assert!(!faults_of_slot_0(&plane).powered_while_off);
        plane.apply_slot(
            1_100,
            0,
            &payload(|w| {
                let _ = Slot::Status(SlotStatus::PRESENT | SlotStatus::PGD).encode(w);
            }),
        );
        assert_eq!(plane.nodes[0].power, PowerState::Off, "a count would fire here");
        assert!(!faults_of_slot_0(&plane).powered_while_off);

        // And the rail is down by the next summary: the dwell goes with
        // it and nothing was ever published.
        summary_status(&mut plane, 2_100, SlotStatus::PRESENT);
        assert_eq!(plane.nodes[0].power, PowerState::Off);
        assert!(!faults_of_slot_0(&plane).any());
        assert_eq!(plane.nodes[0].powered_while_off_since_ms, 0);
    }
}
