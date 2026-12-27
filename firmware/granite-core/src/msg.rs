//! The command vocabulary and the published payloads.
//!
//! One `Command` enum shared by MQTT, the HTTP API and (reduced) Modbus,
//! exactly as the ADR's MQTT table spells it out:
//!
//! ```json
//! {"v":1,"id":"c-7","action":"on","target":3,"args":{}}
//! ```
//!
//! Every payload carries `v`, so a client can tell which vocabulary it is
//! talking to; the HTTP API carries the same number in its `/api/v1`
//! prefix.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::config::{NodesCfg, Section};
use crate::hal::{BootReason, Switch, rom_id_hex};
use crate::node::LastJob;
use crate::observed::{Observed, PlaneObs};
use crate::plane::event::{ClientEvent, kind_name};
use crate::plane::{JobOutcome, NodeOptions, SlotLatch};
use crate::rules::{Fired, RuleAction};
use crate::{DRY_COUNT, NodeId, Target};

/// Version stamped into every payload.
pub const PROTOCOL_VERSION: u8 = 1;

/// The last-will payload. The ADR fixes the shape.
pub const LWT_PAYLOAD: &str = "{\"v\":1,\"online\":false}";

const fn default_v() -> u8 {
    PROTOCOL_VERSION
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The outcome of an `accepted` event, which is always the same one.
const fn accepted_outcome() -> Outcome {
    Outcome::Accepted
}

/// What an `action_failed` event from before [`Outcome`] parses as.
const fn failed_outcome() -> Outcome {
    Outcome::Failed
}

/// What a payload from before [`Outcome`] existed parses as.
///
/// Nothing in the firmware deserialises a [`Reply`] or a [`LastJob`] -
/// both are published, not read - so this only covers a tool that
/// parses an older payload with these types. `ok` is the field to read
/// in that case.
const fn legacy_outcome() -> Outcome {
    Outcome::Done
}

/// Everything a client can ask for.
///
/// The rev C verbs keep their names and their meaning (ADR 0004
/// decision 4), so an MQTT or API client written for the relay
/// controller keeps working; `power_on`, `power_off`, `clear_latch`,
/// `unit_reset` and `plane_reboot` come with the plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandKind {
    /// Rail on if needed, then PWR if the host stays dark.
    On,
    /// Soft-off, escalating per the node's setting.
    Off,
    /// Hold PWR, then cut the rail: the plane cuts it if the host is
    /// still lit, and the controller cuts it if the slot is still
    /// enabled afterwards (ADR 0004, "`force_off` always ends with the
    /// rail down"). The verb of the safety rules.
    ForceOff,
    /// Hold PWR and nothing else: the rail is left alone, whatever the
    /// LED says. Refused on a node with no front panel.
    ForceButtonOff,
    /// Cut the rail now, no button: `power_off` reported as a hard cut.
    ForcePowerOff,
    /// Short RST press.
    Reset,
    /// Rail off, wait, rail on, PWR if the host stays dark.
    Cycle,
    /// Raw press of one button.
    Press,
    /// Staggered `on` over a set of nodes.
    OnAll,
    /// The rail only, no buttons.
    PowerOn,
    /// The rail only, no buttons.
    PowerOff,
    /// Clear a slot's overvoltage latch.
    ClearLatch,
    /// Re-arm a unit board's own hot-swap latch.
    UnitReset,
    /// Reboot a plane.
    PlaneReboot,
    /// Acknowledge a `manual` rule (`args.rule`).
    RuleAck,
    /// Re-enumerate the 1-wire bus.
    ProbeScan,
    /// Read one plane's own log ring (target `planeN`): the lines it
    /// holds come back in the ack's `data` and a fresh read is put in
    /// hand (ADR 0004, "Plane log readout").
    PlaneLog,
    /// Read the configuration (`args.section` for one section).
    ConfigGet,
    /// Write the configuration (`args.section` plus `args.config`).
    ConfigSet,
    /// Confirm every staged section, promoting it into the stored
    /// configuration (ADR 0001 component 6). The same confirm the HTTP
    /// API's `POST /api/v1/config/confirm` performs, so a client that
    /// only has MQTT can finish a commit-confirm cycle.
    ConfigConfirm,
    /// Put every staged section back to its stored value now, instead
    /// of waiting out the confirm window.
    ConfigRevert,
    /// Pull and install a firmware image (`args.url`, `args.sha256`).
    Ota,
    /// Restart the controller.
    Reboot,
    /// Erase everything but the factory namespace (`args.confirm`).
    FactoryReset,
    /// Enable or disable one block-switch port (`args.port` or
    /// `args.node`, `args.enabled`, optional `args.force`).
    SwitchPort,
    /// Write the switch's running configuration to its flash.
    SwitchSave,
    /// Reboot the switch, which drops everything unsaved
    /// (`args.confirm` must be the device id).
    SwitchReboot,
    /// Factory-reset the switch (`args.confirm` must be the device id).
    SwitchFactoryReset,
    /// Read the switch and apply the desired state now.
    SwitchReconcile,
}

impl CommandKind {
    /// Every verb that goes to a plane, in table order (ADR 0004
    /// decision 4).
    pub const PLANE_VERBS: [CommandKind; 14] = [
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
    ];

    /// Wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            CommandKind::On => "on",
            CommandKind::Off => "off",
            CommandKind::ForceOff => "force_off",
            CommandKind::ForceButtonOff => "force_button_off",
            CommandKind::ForcePowerOff => "force_power_off",
            CommandKind::Reset => "reset",
            CommandKind::Cycle => "cycle",
            CommandKind::Press => "press",
            CommandKind::OnAll => "on_all",
            CommandKind::PowerOn => "power_on",
            CommandKind::PowerOff => "power_off",
            CommandKind::ClearLatch => "clear_latch",
            CommandKind::UnitReset => "unit_reset",
            CommandKind::PlaneReboot => "plane_reboot",
            CommandKind::RuleAck => "rule_ack",
            CommandKind::ProbeScan => "probe_scan",
            CommandKind::PlaneLog => "plane_log",
            CommandKind::ConfigGet => "config_get",
            CommandKind::ConfigSet => "config_set",
            CommandKind::ConfigConfirm => "config_confirm",
            CommandKind::ConfigRevert => "config_revert",
            CommandKind::Ota => "ota",
            CommandKind::Reboot => "reboot",
            CommandKind::FactoryReset => "factory_reset",
            CommandKind::SwitchPort => "switch_port",
            CommandKind::SwitchSave => "switch_save",
            CommandKind::SwitchReboot => "switch_reboot",
            CommandKind::SwitchFactoryReset => "switch_factory_reset",
            CommandKind::SwitchReconcile => "switch_reconcile",
        }
    }

    /// True when the verb is for the block switch, which the switch
    /// worker carries out and not the dispatcher (ADR 0006).
    pub const fn is_switch_verb(self) -> bool {
        matches!(
            self,
            CommandKind::SwitchPort
                | CommandKind::SwitchSave
                | CommandKind::SwitchReboot
                | CommandKind::SwitchFactoryReset
                | CommandKind::SwitchReconcile
        )
    }

    /// Parse a verb name.
    pub fn from_str_opt(s: &str) -> Option<Self> {
        let name = s.trim();
        [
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
            CommandKind::PlaneLog,
            CommandKind::ConfigGet,
            CommandKind::ConfigSet,
            CommandKind::ConfigConfirm,
            CommandKind::ConfigRevert,
            CommandKind::Ota,
            CommandKind::Reboot,
            CommandKind::FactoryReset,
            CommandKind::SwitchPort,
            CommandKind::SwitchSave,
            CommandKind::SwitchReboot,
            CommandKind::SwitchFactoryReset,
            CommandKind::SwitchReconcile,
        ]
        .into_iter()
        .find(|k| k.as_str() == name)
    }

    /// True when the verb becomes a plane job: it names a node, a unit
    /// or a plane and finishes asynchronously (ADR 0004 decision 6).
    pub const fn is_plane_verb(self) -> bool {
        matches!(
            self,
            CommandKind::On
                | CommandKind::Off
                | CommandKind::ForceOff
                | CommandKind::ForceButtonOff
                | CommandKind::ForcePowerOff
                | CommandKind::Reset
                | CommandKind::Cycle
                | CommandKind::Press
                | CommandKind::OnAll
                | CommandKind::PowerOn
                | CommandKind::PowerOff
                | CommandKind::ClearLatch
                | CommandKind::UnitReset
                | CommandKind::PlaneReboot
        )
    }

    /// True when the verb acts on a node rather than on a board.
    pub const fn is_node_verb(self) -> bool {
        self.is_plane_verb() && !matches!(self, CommandKind::UnitReset | CommandKind::PlaneReboot)
    }

    /// The target this verb needs: a node, a unit or a plane.
    pub const fn wants(self) -> TargetKind {
        match self {
            CommandKind::UnitReset => TargetKind::Unit,
            CommandKind::PlaneReboot | CommandKind::PlaneLog => TargetKind::Plane,
            _ => TargetKind::Node,
        }
    }
}

/// What kind of thing a verb acts on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// One node, or every present node.
    Node,
    /// One unit board.
    Unit,
    /// One plane.
    Plane,
}

impl core::fmt::Display for CommandKind {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What `args.switch` can say.
///
/// Two verbs with nothing in common share the field: a raw `press`
/// names a node's momentary switch (`"pwr"`, `"rst"`), and a `switch_*`
/// command names one of the two block switches (`1`, `2`, ADR 0006
/// component 26). Each verb reads its own form and ignores the other,
/// which is what keeps `press` on the wire exactly as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SwitchArg {
    /// A node's power or reset button, for `press`.
    Side(Switch),
    /// Block switch 1 or 2, for every `switch_*` command.
    Index(u8),
}

/// The `args` object. Every field is optional; unknown fields are
/// ignored so an older firmware does not choke on a newer client.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Args {
    /// Submit the command even when the controller believes the node is
    /// not there. Accepted and carried for rev C clients; the plane has
    /// the last word on presence and refuses what is not there.
    #[serde(skip_serializing_if = "is_false")]
    pub force: bool,
    /// `off` and `force_off` do not escalate: the short press, or the
    /// hold, and nothing after it (escalation `none`).
    #[serde(skip_serializing_if = "is_false")]
    pub no_escalate: bool,
    /// `cycle` does not wait for the host's LED on the way back up.
    #[serde(skip_serializing_if = "is_false")]
    pub hard: bool,
    /// Which switch a raw `press` uses, or which block switch a
    /// `switch_*` command is for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub switch: Option<SwitchArg>,
    /// Raw `press` duration, 50 ms to 10 s (`press_ms` clamps).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// Rule id for `rule_ack`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rule: Option<u8>,
    /// Section for `config_get` / `config_set`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<Section>,
    /// Document for `config_set`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config: Option<Value>,
    /// Image URL for `ota`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Expected image digest for `ota`, hex.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// Device id, required by `factory_reset` and by the two switch
    /// verbs that interrupt every node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirm: Option<String>,
    /// Block-switch port for `switch_port`, 1-based.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u8>,
    /// The node whose switch port `switch_port` means, as an
    /// alternative to naming the port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub node: Option<NodeId>,
    /// What `switch_port` should set the port to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

impl Args {
    /// True when nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Args::default()
    }

    /// The press duration this command asks for \[ms\], clamped to what
    /// a plane accepts.
    pub fn press_ms(&self) -> u16 {
        let ms = self
            .duration_ms
            .unwrap_or(u32::from(crate::plane::PRESS_MS));
        ms.clamp(
            u32::from(granite_proto::PRESS_MS_MIN),
            u32::from(granite_proto::PRESS_MS_MAX),
        ) as u16
    }

    /// The switch a raw `press` uses; PWR unless the client said RST.
    pub fn press_switch(&self) -> Switch {
        match self.switch {
            Some(SwitchArg::Side(s)) => s,
            _ => Switch::Pwr,
        }
    }

    /// The block switch a `switch_*` command names, when it names one
    /// (ADR 0006 component 26). The number is not checked here: the
    /// dispatcher refuses one that is not 1 or 2 with a reason.
    pub fn switch_index(&self) -> Option<u8> {
        match self.switch {
            Some(SwitchArg::Index(n)) => Some(n),
            _ => None,
        }
    }

    /// The node options these args ask for, on top of the node's own
    /// settings.
    pub fn apply_to(&self, mut opts: NodeOptions) -> NodeOptions {
        if self.no_escalate {
            opts.escalate = granite_proto::Escalate::None;
        }
        if self.hard {
            opts.led_timeout_s = 0;
        }
        opts
    }
}

/// A command as it arrives on `.../cmd`, over the HTTP API, or built from
/// a Modbus register write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    /// Payload version.
    #[serde(default = "default_v")]
    pub v: u8,
    /// Client-chosen id, echoed in the ack.
    pub id: String,
    /// What to do.
    pub action: CommandKind,
    /// On what. Defaults to `all`.
    #[serde(default)]
    pub target: Target,
    /// Arguments.
    #[serde(default, skip_serializing_if = "Args::is_empty")]
    pub args: Args,
    /// Reserved: a per-command signature. The dispatcher has one hook for
    /// it and ignores it today (ADR, "Why trust the broker").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sig: Option<String>,
}

impl Command {
    /// A command with default args and target `all`.
    pub fn new(id: impl Into<String>, action: CommandKind) -> Self {
        Command {
            v: PROTOCOL_VERSION,
            id: id.into(),
            action,
            target: Target::All,
            args: Args::default(),
            sig: None,
        }
    }

    /// Builder: set the target.
    pub fn with_target(mut self, target: Target) -> Self {
        self.target = target;
        self
    }

    /// Builder: set the args.
    pub fn with_args(mut self, args: Args) -> Self {
        self.args = args;
        self
    }

    /// Parse from JSON.
    pub fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }

    /// Serialise to JSON.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}

// ---------------------------------------------------------------------
// The typed end of a command (ADR 0009)
// ---------------------------------------------------------------------

/// How a command ended, from a closed list (ADR 0009 component 1).
///
/// The wire type beside the text: a client switches on this and shows
/// `result` / `error` to people. It is [`JobOutcome`] plus the two
/// states a plane job cannot be in ([`Outcome::Accepted`] before the
/// plane has answered, [`Outcome::Refused`] for a command that never
/// became a job).
///
/// Rules, which [`crate::msg::Reply`] and the tests hold to:
///
/// - `ok` is true exactly for `accepted` and `done`;
/// - `accepted` appears only on a submit reply and on the `accepted`
///   event, never on a finished command;
/// - `refused` appears only on a submit reply: a refused command has no
///   job and no [`crate::jobs::JobRecord`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Handed to the plane; not an end.
    Accepted,
    /// Did what was asked, or there was nothing to do.
    Done,
    /// Checked and turned down: nothing was sent and no job exists.
    Refused,
    /// A plane refused it or the sequence did not reach its goal.
    Failed,
    /// The node, unit or plane was gone when the plane looked.
    Absent,
    /// The plane stopped answering before it reported.
    LinkLost,
    /// The plane answered but never finished.
    TimedOut,
}

impl Outcome {
    /// Lowercase wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Outcome::Accepted => "accepted",
            Outcome::Done => "done",
            Outcome::Refused => "refused",
            Outcome::Failed => "failed",
            Outcome::Absent => "absent",
            Outcome::LinkLost => "link_lost",
            Outcome::TimedOut => "timed_out",
        }
    }

    /// True for the two outcomes a reply reports as `ok`.
    pub const fn is_ok(self) -> bool {
        matches!(self, Outcome::Accepted | Outcome::Done)
    }
}

impl core::fmt::Display for Outcome {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<JobOutcome> for Outcome {
    fn from(o: JobOutcome) -> Self {
        match o {
            JobOutcome::Done => Outcome::Done,
            JobOutcome::Failed => Outcome::Failed,
            JobOutcome::Absent => Outcome::Absent,
            JobOutcome::LinkLost => Outcome::LinkLost,
            JobOutcome::TimedOut => Outcome::TimedOut,
        }
    }
}

/// Why a command ended the way it did (ADR 0009 component 2).
///
/// Optional and from one closed list; which values go with which
/// [`Outcome`] is the ADR's table. A code never changes meaning, a new
/// reason gets a new code, and a client treats a code it does not know
/// as "no code".
///
/// Commands that are not node verbs (`config_set`, `rule_ack`, `ota`,
/// `switch_*`, ...) carry an outcome and no code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// `done`: nothing was written, the node was already there
    /// ([`crate::plane::FinishedJob::already_off`]).
    Already,
    /// `done`: power was taken without a shutdown, because the node has
    /// no front panel ([`crate::plane::HARD_CUT_TEXT`]).
    HardCut,
    /// `done`: the node is not present and its intended-OFF entry was
    /// dropped. No job.
    IntentCleared,
    /// `refused` or `absent`: the node is not present.
    NotPresent,
    /// `refused` or `absent`: the node's plane, or the named plane, is
    /// not present.
    PlaneNotPresent,
    /// `refused` or `absent`: the named unit is not present.
    UnitNotPresent,
    /// `refused`: a group target with no present node.
    NonePresent,
    /// `refused`: the target is not one this verb takes.
    BadTarget,
    /// `refused`: the verb presses a button the node has not got.
    NoFrontPanel,
    /// `refused`, or the plane's result code: an argument is missing or
    /// out of range.
    BadArgument,
    /// `failed`: another sequence was running on the node. Not queued.
    Conflict,
    /// `failed`: the plane's result code.
    Busy,
    /// `failed`: the plane's result code.
    Refused,
    /// `failed`: the plane's result code.
    Failed,
    /// `failed`: the plane's result code. Not in the ADR's table, which
    /// lists the five a plane sends in practice; it is here so every
    /// [`granite_proto::ResultCode`] has a code and the text can always
    /// be rendered from the typed values.
    UnknownTag,
    /// `failed`: the plane's result code, as above. A sequence can fail
    /// with every write accepted (ADR 0004, "As built").
    Ok,
    /// `failed`: the plane's result code, as above.
    Accepted,
    /// `failed`: a rail-on verb ended with the slot latched; see
    /// [`Latch`].
    Latched,
    /// `failed`: the rail came up and PWR was pressed, and the host's
    /// power LED never lit ([`crate::plane::FinishedJob::no_host_light`]).
    /// No board, no front-panel cable, or a host that does not start.
    NoHostLight,
}

impl Code {
    /// Lowercase wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Code::Already => "already",
            Code::HardCut => "hard_cut",
            Code::IntentCleared => "intent_cleared",
            Code::NotPresent => "not_present",
            Code::PlaneNotPresent => "plane_not_present",
            Code::UnitNotPresent => "unit_not_present",
            Code::NonePresent => "none_present",
            Code::BadTarget => "bad_target",
            Code::NoFrontPanel => "no_front_panel",
            Code::BadArgument => "bad_argument",
            Code::Conflict => "conflict",
            Code::Busy => "busy",
            Code::Refused => "refused",
            Code::Failed => "failed",
            Code::UnknownTag => "unknown_tag",
            Code::Ok => "ok",
            Code::Accepted => "accepted",
            Code::Latched => "latched",
            Code::NoHostLight => "no_host_light",
        }
    }
}

impl core::fmt::Display for Code {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<granite_proto::ResultCode> for Code {
    /// The plane's result code, unchanged. The names are
    /// [`crate::jobs::result_code_name`]'s, which is what the text of a
    /// failed job has always carried.
    fn from(code: granite_proto::ResultCode) -> Self {
        use granite_proto::ResultCode as R;
        match code {
            R::Ok => Code::Ok,
            R::Accepted => Code::Accepted,
            R::Busy => Code::Busy,
            R::BadArgument => Code::BadArgument,
            R::Conflict => Code::Conflict,
            R::NotPresent => Code::NotPresent,
            R::UnknownTag => Code::UnknownTag,
            R::Refused => Code::Refused,
            R::Failed => Code::Failed,
        }
    }
}

/// Which latch held a rail down, present exactly when [`Code`] is
/// `latched` (ADR 0009 component 3).
///
/// The values are the fault names of [`crate::observed::NodeFaultsObs`],
/// not the text names of [`SlotLatch`]: the typed field ends the double
/// spelling of `power_limit` without renaming anything that exists, and
/// the text keeps saying `slot latched: power_limit_tripped`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Latch {
    /// The slot's trip latch (`tripped`).
    Tripped,
    /// The plane's power limit tripped on this slot (`power_limit`).
    PowerLimit,
    /// The plane holds the slot's whole unit off (`unit_latched_off`).
    UnitLatchedOff,
}

impl Latch {
    /// The fault name, which is the wire name.
    pub const fn as_str(self) -> &'static str {
        match self {
            Latch::Tripped => "tripped",
            Latch::PowerLimit => "power_limit",
            Latch::UnitLatchedOff => "unit_latched_off",
        }
    }
}

impl core::fmt::Display for Latch {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<SlotLatch> for Latch {
    fn from(latch: SlotLatch) -> Self {
        match latch {
            SlotLatch::Tripped => Latch::Tripped,
            SlotLatch::PowerLimitTripped => Latch::PowerLimit,
            SlotLatch::UnitLatchedOff => Latch::UnitLatchedOff,
        }
    }
}

impl From<Latch> for SlotLatch {
    /// Back to the latch's text name, which is what the sentence of a
    /// latched job carries.
    fn from(latch: Latch) -> Self {
        match latch {
            Latch::Tripped => SlotLatch::Tripped,
            Latch::PowerLimit => SlotLatch::PowerLimitTripped,
            Latch::UnitLatchedOff => SlotLatch::UnitLatchedOff,
        }
    }
}

/// Who asked for a command (ADR 0008 component 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// A client: MQTT, the API or Modbus.
    #[default]
    Client,
    /// The controller, putting an OFF back on a node that is meant to be
    /// off after its plane lost its state.
    Reapply,
    /// The node's boot policy.
    BootPolicy,
    /// A rule.
    Rule,
}

impl Origin {
    /// True for a client, which is what a payload leaves out.
    pub const fn is_client(&self) -> bool {
        matches!(self, Origin::Client)
    }
}

/// The typed end of a command: the three fields every carrier reports
/// under the same names (ADR 0009 component 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct End {
    /// How it ended.
    pub outcome: Outcome,
    /// Why, when there is a reason to name.
    pub code: Option<Code>,
    /// Which latch, present exactly when `code` is `latched`.
    pub latch: Option<Latch>,
}

impl End {
    /// An end with no code.
    pub const fn of(outcome: Outcome) -> Self {
        End {
            outcome,
            code: None,
            latch: None,
        }
    }

    /// An end with a code.
    pub const fn coded(outcome: Outcome, code: Code) -> Self {
        End {
            outcome,
            code: Some(code),
            latch: None,
        }
    }

    /// The end of a rail-on verb whose slot stayed latched: `failed`
    /// with `latched` and the latch itself.
    pub const fn latched(latch: Latch) -> Self {
        End {
            outcome: Outcome::Failed,
            code: Some(Code::Latched),
            latch: Some(latch),
        }
    }

    /// The text for this end, as one command's `result` or `error`
    /// (ADR 0009 component 7).
    pub fn text(&self) -> String {
        self.rendered(1, 0).to_string()
    }

    /// The text for a command that became `total` plane jobs, `failed`
    /// of which did not end `done`.
    pub const fn rendered(&self, total: u16, failed: u16) -> EndText {
        EndText {
            end: *self,
            total,
            failed,
        }
    }
}

/// The one renderer of a command's text (ADR 0009 component 7).
///
/// `result` and `error` are this `Display`, so the sentence and the
/// typed fields cannot disagree. The strings are byte for byte the ones
/// the firmware has always produced, which the table test over the
/// ADR's `code` table pins.
///
/// A refusal is the exception by design: its sentence names the node or
/// the plane it is about, so it travels with the code in
/// [`crate::dispatch::Refusal`] and this renderer never sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndText {
    end: End,
    total: u16,
    failed: u16,
}

impl core::fmt::Display for EndText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // A command over more than one node reports the group: how many
        // of its jobs failed, and the worst outcome of them.
        if self.total > 1 {
            if self.failed > 0 {
                return write!(
                    f,
                    "{} of {} failed: {}",
                    self.failed, self.total, self.end.outcome
                );
            }
            return f.write_str(self.end.outcome.as_str());
        }
        match (self.end.outcome, self.end.code, self.end.latch) {
            (Outcome::Done, Some(Code::HardCut), _) => f.write_str(crate::plane::HARD_CUT_TEXT),
            (Outcome::Done, Some(Code::IntentCleared), _) => f.write_str("cleared"),
            (_, Some(Code::Latched), Some(latch)) => {
                write!(f, "{}", SlotLatch::from(latch).text())
            }
            // The plane's reason behind a job that did not do what it
            // was asked: `failed: conflict`, `absent: not_present`.
            (outcome, Some(code), _) if !outcome.is_ok() && outcome != Outcome::Refused => {
                write!(f, "{outcome}: {code}")
            }
            (outcome, _, _) => f.write_str(outcome.as_str()),
        }
    }
}

/// The ack published on `.../ack/<id>` and returned by the HTTP API.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    /// Payload version.
    #[serde(default = "default_v")]
    pub v: u8,
    /// Id of the command this answers.
    pub id: String,
    /// Whether the command was accepted or completed successfully.
    ///
    /// Always `outcome.is_ok()` (ADR 0009 component 1).
    pub ok: bool,
    /// How the command ended, typed (ADR 0009 component 1). This and
    /// [`Reply::code`] are what a client acts on; `result` and `error`
    /// are the same thing in words, for people.
    #[serde(default = "legacy_outcome")]
    pub outcome: Outcome,
    /// Why it ended that way, when there is a reason to name
    /// (ADR 0009 component 2). Left out of the payload when there is
    /// none, and never present on a group command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
    /// Which latch held the rail down, present exactly when `code` is
    /// `latched` (ADR 0009 component 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latch: Option<Latch>,
    /// How many plane jobs this command became, for a command over more
    /// than one node (ADR 0009 component 5). Absent for a single node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u16>,
    /// How many of those jobs did not end `done`. Absent for a single
    /// node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_count: Option<u16>,
    /// Short outcome string ("accepted", "ok", "done", "absent", ...).
    pub result: Option<String>,
    /// Error text when `ok` is false.
    pub error: Option<String>,
    /// The plane job this command became, when it became one (ADR 0004
    /// decision 6): the ack that follows the plane's result carries the
    /// same number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<crate::plane::JobId>,
    /// True when this verb took the host's power away without a
    /// shutdown, because the node has no front panel (ADR 0004, "Nodes
    /// without a front panel"). The `result` text says the same thing in
    /// words ([`crate::plane::HARD_CUT_TEXT`]).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hard_cut: bool,
    /// True when the controller had to cut the slot's rail itself to end
    /// the verb: an `off` whose host kept drawing, or a `force_off`
    /// whose node-off sequence left the rail up (ADR 0004, "`force_off`
    /// always ends with the rail down").
    ///
    /// Not a hard cut: PWR was held first. With `ok` false it says the
    /// cut was sent and the sequence around it did not end cleanly.
    #[serde(default, skip_serializing_if = "is_false")]
    pub rail_cut: bool,
    /// Payload for the commands that return data (`config_get`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Reply {
    /// A successful reply: `done` with no code, which is what every
    /// command that is not a node verb answers when it worked
    /// (ADR 0009 component 2).
    pub fn ok(id: impl Into<String>, result: impl Into<String>) -> Self {
        Reply {
            v: PROTOCOL_VERSION,
            id: id.into(),
            ok: true,
            outcome: Outcome::Done,
            code: None,
            latch: None,
            total: None,
            failed_count: None,
            result: Some(result.into()),
            error: None,
            job: None,
            hard_cut: false,
            rail_cut: false,
            data: None,
        }
    }

    /// The reply for a queued command: the final outcome arrives later
    /// as an `action_done` event and the ack on completion (ADR 0004
    /// decision 6).
    pub fn accepted(id: impl Into<String>) -> Self {
        Reply::ok(id, "accepted").with_end(End::of(Outcome::Accepted))
    }

    /// Builder: note the plane job this command became.
    pub fn with_job(mut self, job: crate::plane::JobId) -> Self {
        self.job = Some(job);
        self
    }

    /// Builder: mark the result a hard cut, the rail taken away with no
    /// shutdown (ADR 0004, "Nodes without a front panel").
    pub fn with_hard_cut(mut self, hard_cut: bool) -> Self {
        self.hard_cut = hard_cut;
        self
    }

    /// Builder: mark the result as one the controller had to cut the
    /// rail for (ADR 0004, "`force_off` always ends with the rail
    /// down").
    pub fn with_rail_cut(mut self, rail_cut: bool) -> Self {
        self.rail_cut = rail_cut;
        self
    }

    /// A failed reply: `refused` with no code, which is what a command
    /// that is not a node verb answers when it is turned down
    /// (ADR 0009 component 2). A node verb's refusal names its reason
    /// and goes through [`Reply::refused`].
    pub fn err(id: impl Into<String>, error: impl Into<String>) -> Self {
        Reply {
            v: PROTOCOL_VERSION,
            id: id.into(),
            ok: false,
            outcome: Outcome::Refused,
            code: None,
            latch: None,
            total: None,
            failed_count: None,
            result: None,
            error: Some(error.into()),
            job: None,
            hard_cut: false,
            rail_cut: false,
            data: None,
        }
    }

    /// A node verb the dispatcher turned down: the refusal's own
    /// sentence, with its code (ADR 0009 components 2 and 7).
    pub fn refused(id: impl Into<String>, refusal: &crate::dispatch::Refusal) -> Self {
        Reply::err(id, refusal.text.clone()).with_end(End::coded(Outcome::Refused, refusal.code))
    }

    /// Builder: attach data.
    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    /// Builder: the typed end, with the text left where it is.
    ///
    /// `ok` follows the outcome and the text moves to the field that
    /// matches it, so `ok == outcome.is_ok()` holds for every reply the
    /// firmware builds (ADR 0009 component 1).
    pub fn with_end(mut self, end: End) -> Self {
        self.outcome = end.outcome;
        self.code = end.code;
        self.latch = end.latch;
        let ok = end.outcome.is_ok();
        if ok != self.ok {
            let text = self.result.take().or_else(|| self.error.take());
            if ok {
                self.result = text;
            } else {
                self.error = text;
            }
            self.ok = ok;
        }
        self
    }

    /// The reply for one finished command: the typed end and the text
    /// rendered from it (ADR 0009 component 7).
    pub fn of_end(id: impl Into<String>, end: End) -> Self {
        Reply::of_group(id, end, 1, 0)
    }

    /// The reply for a finished command that became `total` plane jobs,
    /// `failed` of which did not end `done` (ADR 0009 component 5).
    ///
    /// The group counts are published only when there is a group: a
    /// command on one node answers as it always did.
    pub fn of_group(id: impl Into<String>, end: End, total: u16, failed: u16) -> Self {
        let text = end.rendered(total, failed).to_string();
        let reply = if end.outcome.is_ok() {
            Reply::ok(id, text)
        } else {
            Reply::err(id, text)
        }
        .with_end(end);
        if total > 1 {
            Reply {
                total: Some(total),
                failed_count: Some(failed),
                ..reply
            }
        } else {
            reply
        }
    }

    /// The reply for a job the plane has finished.
    pub fn of_outcome(id: impl Into<String>, outcome: JobOutcome, code: Option<Code>) -> Self {
        Reply::of_end(
            id,
            End {
                outcome: outcome.into(),
                code,
                latch: None,
            },
        )
    }

    /// Serialise to JSON.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}

/// What happened, as published on `.../event`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventKind {
    /// A node's state changed on one of its two axes (ADR 0004
    /// decision 3).
    NodeState {
        /// Node.
        node: NodeId,
        /// The rail: `off`, `on`, `starting`, `fault`, `absent`,
        /// `unknown`.
        power: String,
        /// The host: `off`, `on`, `sleep`, `unknown`.
        host: String,
    },
    /// A command was accepted and became a plane job.
    Accepted {
        /// Command id.
        id: String,
        /// Verb.
        action: CommandKind,
        /// Target.
        target: Target,
        /// The plane job it became.
        job: crate::plane::JobId,
        /// Always [`Outcome::Accepted`]: this event is the one place
        /// besides a submit reply where that outcome appears
        /// (ADR 0009 component 1).
        #[serde(default = "accepted_outcome")]
        outcome: Outcome,
    },
    /// A plane job finished as asked.
    ActionDone {
        /// Command id.
        id: String,
        /// Node, absent for a unit, a plane or a group.
        node: Option<NodeId>,
        /// Verb.
        action: CommandKind,
        /// Outcome string ("done", or
        /// [`crate::plane::HARD_CUT_TEXT`] for a hard cut), rendered
        /// from the typed fields below (ADR 0009 component 7).
        result: String,
        /// How it ended, typed (ADR 0009 component 5): `done` here.
        #[serde(default = "legacy_outcome")]
        outcome: Outcome,
        /// Why, when there is a reason to name (`already`, `hard_cut`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<Code>,
        /// Never set on a done job; the field is here so every carrier
        /// of an end has the same three names.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        latch: Option<Latch>,
        /// True when the verb cut the node's rail with no shutdown,
        /// because it has no front panel (ADR 0004, "Nodes without a
        /// front panel"). Rules and Modbus command words run the same
        /// mapping and have no place for the text, so this flag is what
        /// records it.
        #[serde(default, skip_serializing_if = "is_false")]
        hard_cut: bool,
        /// True when the controller had to cut the slot's rail itself to
        /// end the verb (ADR 0004, "`force_off` always ends with the
        /// rail down"). A `force_off` that failed around its cut
        /// reports `action_failed`, and the flag is then in the ack.
        #[serde(default, skip_serializing_if = "is_false")]
        rail_cut: bool,
    },
    /// A plane job did not reach its goal.
    ActionFailed {
        /// Command id.
        id: String,
        /// Node, absent for a unit, a plane or a group.
        node: Option<NodeId>,
        /// Verb.
        action: CommandKind,
        /// Why ("failed: not_present", "absent", "link_lost", ...),
        /// rendered from the typed fields below (ADR 0009 component 7).
        error: String,
        /// How it ended, typed (ADR 0009 component 5): `failed`,
        /// `absent`, `link_lost` or `timed_out`.
        #[serde(default = "failed_outcome")]
        outcome: Outcome,
        /// Why, when the plane named a reason or the slot was latched.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<Code>,
        /// Which latch, present exactly when `code` is `latched`
        /// (ADR 0009 component 3).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        latch: Option<Latch>,
        /// True when the verb cut the node's rail with no shutdown, as
        /// in [`EventKind::ActionDone`].
        #[serde(default, skip_serializing_if = "is_false")]
        hard_cut: bool,
        /// True when the controller cut the slot's rail itself
        /// (ADR 0004, "`force_off` always ends with the rail down").
        ///
        /// A failed job carries this as much as a done one does, and it
        /// matters more: a `force_off` with escalation `none` always
        /// ends `failed` - the plane never saw the host go dark - and
        /// the rail is down all the same. The transports build the final
        /// ack of an accepted command out of this event, so a flag that
        /// is not here is lost (`mqtt::resolve_from_event`,
        /// `http::finished_reply`).
        #[serde(default, skip_serializing_if = "is_false")]
        rail_cut: bool,
    },
    /// Something the plane client learned: a plane found, lost or
    /// rebooted, a slot or unit event the plane raised, a config set
    /// pushed or refused, a plane firmware update, the OFF commands
    /// re-applied after a plane lost its intended state (ADR 0004
    /// decision 7: "new event kinds for the plane events").
    ///
    /// `what` is the kind: the plane's own event names (`slot_on`,
    /// `tripped`, `unit_hot_swap_latched_off`, `sequence_failed`,
    /// ...) and the client's (`plane_found`, `plane_lost`,
    /// `plane_rebooted`, `address_collision`, `events_lost`,
    /// `config_pushed`, `config_refused`, `update_confirmed`,
    /// `update_failed`, `intended_off_reapplied`).
    Plane {
        /// Which kind.
        what: String,
        /// The plane's address, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<u8>,
        /// The node, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        /// The unit, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unit: Option<u8>,
        /// Free text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    /// Something the switch worker learned (ADR 0006 component 21).
    ///
    /// One kind with a `what`, like [`EventKind::Plane`], rather than
    /// nine kinds: the firmware's event vocabulary already works that
    /// way and a consumer filters on `what`.
    ///
    /// `what` is one of `switch_port` (link, speed or admin state
    /// changed), `switch_reboot`, `switch_unreachable`,
    /// `switch_reachable`, `switch_drift`, `switch_reconciled`,
    /// `switch_reverted`, `switch_refused`, `switch_mismatch`,
    /// `switch_fw_unknown`, `switch_saved`, `switch_mgmt_exposed`
    /// (ports outside the uplink and the controller's own port carry
    /// VLAN 1, the `detail` lists them), `switch_mgmt_closed` (none
    /// does any more) and the node-to-port map of ADR 0006 component
    /// 22: `switch_node_bound`, `switch_node_moved`,
    /// `switch_node_unbound` and `switch_node_mismatch` (what the
    /// power actions proved is not what `desired` labels the port
    /// with).
    Switch {
        /// Which kind.
        what: String,
        /// Which of the two block switches, left out for switch 1 so an
        /// event of a controller with one switch is what it always was
        /// (ADR 0006 component 26).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        switch: Option<u8>,
        /// The switch port, when it is about one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        port: Option<u8>,
        /// The node on that port, when the configuration names one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<NodeId>,
        /// Free text: the link state and speed, the ops applied, what
        /// drifted, how a revert was done.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    /// A rule fired.
    RuleFired {
        /// Rule id.
        rule: u8,
        /// Rule name.
        name: String,
        /// What it asked for.
        action: String,
        /// On what.
        target: Target,
        /// The value that tripped it; null when the rule tripped on a
        /// missing value (`"missing": "trip"`).
        value: Option<i32>,
        /// Whether it needs an ack before it can fire again.
        needs_ack: bool,
    },
    /// Hardware trouble.
    Fault {
        /// Fault class.
        fault: String,
        /// Node, when a job was involved.
        node: Option<NodeId>,
        /// Command id, when a job was involved.
        id: Option<String>,
    },
    /// Firmware update progress.
    Ota {
        /// `started`, `downloading`, `verified`, `pending_verify`,
        /// `valid`, `rolled_back`, `failed`.
        phase: String,
        /// Percent, when known.
        progress: Option<u8>,
        /// Free text.
        detail: Option<String>,
    },
    /// Something the HTTP API wants on the record: a login, a failed
    /// login, a lockout, a recovery attempt, a password or key change
    /// (ADR components 8 and 13).
    Security {
        /// `login`, `login_failed`, `login_lockout`, `password_set`,
        /// `password_changed`, `token_created`, `token_deleted`,
        /// `fleet_key_set`, `device_cert_set`, `mqtt_credentials_set`,
        /// `recover_accepted`, `recover_failed`.
        what: String,
        /// Free text.
        detail: Option<String>,
        /// Peer address, when the transport knows it.
        peer: Option<String>,
    },
    /// Something about the system itself the controller wants on the
    /// record (ADR 0001 component 27, "Memory budget").
    ///
    /// `what` is one of `heap_low` (free heap or the largest free block
    /// went under the threshold), `heap_ok` (it came back, with the
    /// hysteresis) and `coredump` (a dump of the previous boot is in
    /// flash; the `detail` carries the task, the program counter, the
    /// return address, the exception cause and the image's ELF
    /// SHA-256).
    Sys {
        /// Which kind.
        what: String,
        /// Free text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    /// Configuration changed, or a section fell back to defaults.
    Config {
        /// Which section, when it is about one.
        section: Option<Section>,
        /// `set`, `fallback`, `imported`, `staged`, `confirmed`,
        /// `reverted`, `factory_reset`.
        change: String,
        /// Free text.
        detail: Option<String>,
    },
}

impl EventKind {
    /// The typed end this event carries, for the three kinds that
    /// report how a command went (ADR 0009 component 5).
    ///
    /// The transports build the final ack of an accepted command out of
    /// the event (`mqtt::resolve_from_event`, `http::finished_reply`),
    /// so this is what carries the typed fields into that ack.
    pub fn end(&self) -> Option<End> {
        match self {
            EventKind::Accepted { outcome, .. } => Some(End::of(*outcome)),
            EventKind::ActionDone {
                outcome,
                code,
                latch,
                ..
            }
            | EventKind::ActionFailed {
                outcome,
                code,
                latch,
                ..
            } => Some(End {
                outcome: *outcome,
                code: *code,
                latch: *latch,
            }),
            _ => None,
        }
    }
}

/// An event with its timestamp.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// Payload version.
    #[serde(default = "default_v")]
    pub v: u8,
    /// Monotonic milliseconds since boot.
    pub ts: u64,
    /// What happened.
    #[serde(flatten)]
    pub kind: EventKind,
}

impl Event {
    /// Wrap a kind.
    pub fn new(ts: u64, kind: EventKind) -> Self {
        Event {
            v: PROTOCOL_VERSION,
            ts,
            kind,
        }
    }

    /// Serialise to JSON.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}

/// Translate one of the plane client's events into a published event
/// (ADR 0004 decision 7).
///
/// A finished job is not one of these: the firmware answers it with the
/// ack and the `action_done` / `action_failed` event of the command that
/// asked for it, which [`crate::jobs`] builds. A plane log line is not
/// one either: it is a log line, and the firmware puts it in the
/// controller's log ring under the target `planeN`, which is what
/// publishes it on `.../log` (ADR 0004, "Plane log readout").
pub fn event_from_client(ev: &ClientEvent, ts: u64) -> Option<Event> {
    use alloc::string::ToString as _;

    if matches!(
        ev,
        ClientEvent::JobFinished { .. } | ClientEvent::PlaneLog { .. }
    ) {
        return None;
    }
    let detail = match ev {
        ClientEvent::PlaneFound {
            firmware,
            boot_count,
            ..
        } => Some(format!(
            "firmware {}, boot {boot_count}",
            crate::observed::version_string(*firmware)
        )),
        ClientEvent::PlaneRebooted {
            boot_count,
            reset_cause,
            intended_state_lost,
            ..
        } => Some(format!(
            "boot {boot_count}, reset cause {reset_cause}{}",
            if *intended_state_lost {
                ", intended state lost"
            } else {
                ""
            }
        )),
        ClientEvent::EventsLost { count, .. } => Some(format!("{count} events lost")),
        ClientEvent::ConfigPushed { hash, .. } => Some(format!("hash {hash:#010x}")),
        ClientEvent::UpdateConfirmed { version, .. } => {
            Some(crate::observed::version_string(*version))
        }
        ClientEvent::UpdateFailed {
            version, reason, ..
        } => Some(format!(
            "{} at {}",
            crate::observed::version_string(*version),
            reason.as_str()
        )),
        ClientEvent::IntendedOffReapplied { nodes, .. } => Some(
            nodes
                .iter()
                .map(|n| n.to_string())
                .collect::<Vec<String>>()
                .join(","),
        ),
        ClientEvent::Node { kind, .. } | ClientEvent::Plane { kind, .. } => {
            Some(String::from(kind_name(*kind)))
        }
        ClientEvent::Unit { kind, unit, .. } => Some(format!("unit {unit}: {}", kind_name(*kind))),
        _ => None,
    };
    Some(Event::new(
        ts,
        EventKind::Plane {
            what: String::from(ev.as_str()),
            address: ev.address(),
            node: ev.node(),
            unit: match ev {
                ClientEvent::Unit { unit, .. } => Some(*unit),
                _ => None,
            },
            detail,
        },
    ))
}

/// A switch event, which is always built the same way.
///
/// `which` is the switch it came from: switch 1 carries no `switch`
/// field at all, so its events are byte for byte what they were before
/// a second switch existed (ADR 0006 component 26).
pub fn switch_event(
    ts: u64,
    which: crate::config::SwitchId,
    what: &str,
    port: Option<u8>,
    node: Option<NodeId>,
    detail: Option<String>,
) -> Event {
    Event::new(
        ts,
        EventKind::Switch {
            what: String::from(what),
            switch: match which {
                crate::config::SwitchId::One => None,
                crate::config::SwitchId::Two => Some(which.num()),
            },
            port,
            node,
            detail,
        },
    )
}

/// Translate a fired rule into a published event.
pub fn event_from_rule(f: &Fired, ts: u64) -> Event {
    let action = match f.action {
        RuleAction::Act { kind } => String::from(kind.as_str()),
        RuleAction::Event => String::from("event"),
    };
    Event::new(
        ts,
        EventKind::RuleFired {
            rule: f.rule_id,
            name: f.name.clone(),
            action,
            target: f.target,
            value: f.value,
            needs_ack: f.rearm == crate::rules::Rearm::Manual,
        },
    )
}

/// One `sys` event (ADR 0001 component 27).
pub fn sys_event(ts: u64, what: &str, detail: Option<String>) -> Event {
    Event::new(
        ts,
        EventKind::Sys {
            what: String::from(what),
            detail,
        },
    )
}

/// The heap figures `status` carries (ADR 0001 component 27).
///
/// All three in bytes: free now, the least free since boot, and the
/// largest block a single allocation could still get.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeapStatus {
    /// Free heap right now.
    pub free: u32,
    /// Least free heap since boot.
    pub low: u32,
    /// Largest free block.
    pub largest: u32,
}

/// The retained `.../status` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// Payload version.
    #[serde(default = "default_v")]
    pub v: u8,
    /// True in the live payload, false in the last will.
    pub online: bool,
    /// Firmware version string.
    pub fw: String,
    /// Current IPv4 address.
    pub ip: String,
    /// Seconds since boot.
    pub uptime_s: u32,
    /// Why this boot happened.
    pub boot_reason: String,
    /// This run's boot id: eight lower-case hex digits, made once at
    /// start and never written to flash (ADR 0009 component 4). A
    /// different value between two reads is the statement "the
    /// controller restarted". Absent on a build that has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boot: Option<String>,
    /// The heap figures, when the platform reported them (ADR 0001
    /// component 27). Left out of the payload when it did not, so a
    /// consumer written before this field still sees what it knew.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heap: Option<HeapStatus>,
}

impl Status {
    /// The live payload.
    pub fn online(fw: &str, ip: &str, uptime_s: u32, boot_reason: BootReason) -> Self {
        Status {
            v: PROTOCOL_VERSION,
            online: true,
            fw: String::from(fw),
            ip: String::from(ip),
            uptime_s,
            boot_reason: String::from(boot_reason.as_str()),
            boot: None,
            heap: None,
        }
    }

    /// Builder: attach this run's boot id (ADR 0009 component 4).
    pub fn with_boot(mut self, boot: impl Into<String>) -> Self {
        let boot = boot.into();
        self.boot = if boot.is_empty() { None } else { Some(boot) };
        self
    }

    /// Builder: attach the heap figures.
    pub fn with_heap(mut self, free: u32, low: u32, largest: u32) -> Self {
        self.heap = Some(HeapStatus {
            free,
            low,
            largest,
        });
        self
    }

    /// Serialise to JSON.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }
}

/// One node inside the `.../state` payload (ADR 0004 decision 7).
///
/// The telemetry is rounded: 0.1 V, 0.1 A, whole watts, whole degrees,
/// whole watt-hours. That is what keeps a publisher that republishes
/// "on change" from firing on sensor noise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeStatePayload {
    /// Node id 1-64.
    pub node: NodeId,
    /// User name.
    pub name: String,
    /// Plane number 0-7.
    pub plane: u8,
    /// Slot on the plane, 0-7.
    pub slot: u8,
    /// Unit board, 0-3.
    pub unit: u8,
    /// The rail: `off`, `on`, `starting`, `fault`, `absent`, `unknown`.
    pub power: String,
    /// The host: `off`, `on`, `sleep`, `unknown`.
    pub host: String,
    /// False on a node with no front-panel cable (ADR 0004, "Nodes
    /// without a front panel"): `on` and `off` are the rail, `reset` and
    /// `press` are refused, and `host` stays `unknown`.
    #[serde(default = "crate::observed::yes")]
    pub front_panel: bool,
    /// True while the plane runs a sequence on this slot.
    #[serde(skip_serializing_if = "is_false")]
    pub busy: bool,
    /// True when the node is in the controller's intended-OFF set
    /// (ADR 0009 component 6): it will be cut again after a plane power
    /// loss, with its boot policy skipped. Absent from the payload when
    /// false. A node that is not present has no payload at all, so a
    /// dropped entry is told through `code: intent_cleared` instead.
    #[serde(default, skip_serializing_if = "is_false")]
    pub intended_off: bool,
    /// Volts.
    pub v: f32,
    /// Amperes.
    pub a: f32,
    /// Watts.
    pub w: u16,
    /// Lowest power seen since the last min / max clear \[W\].
    pub w_min: u16,
    /// Highest power seen since the last min / max clear \[W\].
    pub w_max: u16,
    /// Slot temperature in degrees Celsius.
    pub temp_c: i16,
    /// Energy since the plane's first boot, in watt-hours.
    pub energy_wh: u64,
    /// The plane's module class code (SLOT 0x22): the entry of the ID
    /// table in docs/pm-interface.md, 0 for no module. Carried through
    /// as the plane's own code; nothing here interprets it.
    pub module_class: u8,
    /// The module ID as the plane's ADC read it (SLOT 0x23), in counts
    /// of 4096 full scale: the raw figure `module_class` was decided
    /// from. Full scale is an open ID, which is what an empty slot
    /// reads.
    #[serde(default)]
    pub module_id_raw: u16,
    /// The plane will not switch this slot on: its module ID read
    /// open, shorted or outside the ID table (plane ADR 0002 decision
    /// 7e). Absent when false, and not in `faults`: an empty slot
    /// reads an open ID too, and that is `absent`.
    #[serde(default, skip_serializing_if = "is_false")]
    pub id_fault: bool,
    /// Which faults are set, by name; absent when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub faults: Vec<String>,
    /// Last job the controller gave this node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_job: Option<LastJob>,
}

/// One unit board inside the `.../state` payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnitPayload {
    /// Unit index 0-3.
    pub unit: u8,
    /// True when the unit answers on the chain.
    pub present: bool,
    /// True when its own hot-swap latched off.
    #[serde(skip_serializing_if = "is_false")]
    pub latched_off: bool,
    /// Input volts.
    pub v: f32,
    /// Input amperes.
    pub a: f32,
    /// Input watts.
    pub w: u16,
    /// Input temperature in degrees Celsius.
    pub temp_c: i16,
}

/// One plane inside the `.../state` payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanePayload {
    /// Plane number 0-7.
    pub plane: u8,
    /// Its I2C address.
    pub address: u8,
    /// What kind of plane it says it is.
    #[serde(rename = "type")]
    pub plane_type: String,
    /// Firmware version.
    pub firmware: String,
    /// Core input (bus) volts.
    pub bus_v: f32,
    /// Core temperature in degrees Celsius, `null` when the plane sends
    /// no reading. The key is always there, like `probes[].temp_c`.
    pub temp_c: Option<i16>,
    /// Boot count.
    pub boot_count: u32,
    /// Seconds since the plane booted.
    pub uptime_s: u32,
    /// What the plane says about its running image.
    pub image_state: String,
    /// True while a sequence runs on any of its slots.
    #[serde(skip_serializing_if = "is_false")]
    pub sequence_running: bool,
    /// True while it says its intended state is lost.
    #[serde(skip_serializing_if = "is_false")]
    pub intended_state_lost: bool,
    /// The unit boards.
    pub units: Vec<UnitPayload>,
}

/// One probe inside the `.../state` payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProbePayload {
    /// Modbus slot, 1-based.
    pub slot: u8,
    /// ROM id, 16 hex digits.
    pub rom: String,
    /// User name.
    pub name: String,
    /// Degrees Celsius, `null` when the probe did not answer.
    pub temp_c: Option<f32>,
}

/// The retained `.../state` payload: the full snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct State {
    /// Payload version.
    #[serde(default = "default_v")]
    pub v: u8,
    /// Monotonic milliseconds of the snapshot.
    pub ts: u64,
    /// Every present node, by id (ADR 0004 decision 2: a node that is
    /// not present is not listed).
    pub nodes: Vec<NodeStatePayload>,
    /// Every plane that answers.
    pub planes: Vec<PlanePayload>,
    /// Probes in slot order.
    pub probes: Vec<ProbePayload>,
    /// Board temperature in degrees Celsius.
    pub board_temp_c: Option<f32>,
    /// Bus voltage in volts.
    pub vin_v: Option<f32>,
    /// Dry contacts, index 0 is input 1; `null` when never read.
    pub dry_in: Option<Vec<bool>>,
    /// The block switch, absent while none is configured (ADR 0006
    /// component 21). The counters are not in here: they move on their
    /// own and go to `.../switch/counters`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch: Option<crate::switch::SwitchObs>,
    /// The second block switch, in the same shape and absent while
    /// `switch2` is not enabled (ADR 0006 component 26). Its counters
    /// go to `.../switch2/counters`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switch2: Option<crate::switch::SwitchObs>,
    /// Ethernet link.
    pub link_up: bool,
    /// MQTT session.
    pub mqtt_connected: bool,
    /// Seconds since boot.
    pub uptime_s: u32,
}

impl State {
    /// Build the payload from the snapshot plus the names in config.
    pub fn from_observed(o: &Observed, nodes_cfg: &NodesCfg, ts: u64) -> Self {
        let nodes: Vec<NodeStatePayload> = o
            .nodes
            .iter()
            .map(|obs| NodeStatePayload {
                node: obs.node,
                name: nodes_cfg.name_of(obs.node),
                plane: obs.plane,
                slot: obs.slot,
                unit: obs.unit,
                power: String::from(obs.power.as_str()),
                host: String::from(obs.host.as_str()),
                front_panel: obs.front_panel,
                busy: obs.busy,
                intended_off: obs.intended_off,
                v: f32::from(obs.telemetry.volts_tenths()) / 10.0,
                a: f32::from(obs.telemetry.amps_tenths()) / 10.0,
                w: obs.telemetry.watts_whole(),
                w_min: div_round_u16(obs.telemetry.watts_min, 10),
                w_max: div_round_u16(obs.telemetry.watts_max, 10),
                temp_c: obs.telemetry.temp_whole_c(),
                energy_wh: obs.telemetry.energy_wh(),
                module_class: obs.telemetry.module_class,
                module_id_raw: obs.telemetry.module_id_raw,
                id_fault: obs.id_fault,
                faults: fault_names(&obs.faults),
                last_job: obs.last_job.clone(),
            })
            .collect();
        let planes: Vec<PlanePayload> = o.planes.iter().map(plane_payload).collect();
        let probes = o
            .probes
            .iter()
            .enumerate()
            .map(|(i, p)| ProbePayload {
                slot: (i + 1) as u8,
                rom: rom_id_hex(p.rom),
                name: p.name.clone(),
                temp_c: p.centi_c.map(|c| c as f32 / 100.0),
            })
            .collect();
        State {
            v: PROTOCOL_VERSION,
            ts,
            nodes,
            planes,
            probes,
            board_temp_c: o.board_temp.value.map(|c| c as f32 / 100.0),
            vin_v: o.vin_mv.value.map(|mv| mv as f32 / 1000.0),
            dry_in: o.dry_in.value.map(|bits| {
                (0..DRY_COUNT)
                    .map(|i| bits & (1 << i) != 0)
                    .collect::<Vec<bool>>()
            }),
            switch: o.switch.clone(),
            switch2: o.switch2.clone(),
            link_up: o.link_up.value,
            mqtt_connected: o.mqtt_connected.value,
            uptime_s: o.uptime_s.value,
        }
    }

    /// Serialise to JSON.
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    /// True when `self` says nothing new compared with `published`, the
    /// payload last sent: what the retained `state` is republished on.
    ///
    /// `ts` and `uptime_s` move on their own and are ignored. `vin_v`
    /// counts as unchanged while it stays within [`VIN_DEADBAND_V`] of
    /// the published figure: the ADC wanders by a count (~11 mV, rev C
    /// bench 2026-11-08), which otherwise republished `state` every
    /// second. Compared against the published value, not the previous
    /// sample, so a slow drift still goes out once it adds up.
    pub fn same_content(&self, published: &State) -> bool {
        let vin_close = match (self.vin_v, published.vin_v) {
            (Some(now), Some(then)) => (now - then).abs() < VIN_DEADBAND_V,
            (None, None) => true,
            _ => false,
        };
        let mut a = self.clone();
        let mut b = published.clone();
        a.ts = 0;
        b.ts = 0;
        a.uptime_s = 0;
        b.uptime_s = 0;
        a.vin_v = None;
        b.vin_v = None;
        // The switch's uptime moves on its own, like the controller's:
        // it must not republish `state` on every poll.
        for state in [&mut a, &mut b] {
            for switch in [state.switch.as_mut(), state.switch2.as_mut()].into_iter().flatten() {
                switch.uptime_s = 0;
            }
        }
        vin_close && a == b
    }
}

/// How far `vin_v` may move from the published `state` before it counts
/// as a change \[V\] (see [`State::same_content`]).
pub const VIN_DEADBAND_V: f32 = 0.05;

/// Round a plane's deciwatt figure to whole watts.
fn div_round_u16(value: u16, by: u16) -> u16 {
    (value + by / 2) / by
}

/// The names of the faults that are set.
fn fault_names(f: &crate::observed::NodeFaultsObs) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (set, name) in [
        (f.absent, "absent"),
        (f.tripped, "tripped"),
        (f.power_limit, "power_limit"),
        (f.retry_limit, "retry_limit"),
        (f.unit_latched_off, "unit_latched_off"),
        (f.cross_check, "cross_check"),
        (f.powered_while_off, "powered_while_off"),
    ] {
        if set {
            out.push(String::from(name));
        }
    }
    out
}

/// One plane of the state payload.
fn plane_payload(p: &PlaneObs) -> PlanePayload {
    PlanePayload {
        plane: p.plane,
        address: p.address,
        plane_type: p.plane_type.clone(),
        firmware: p.firmware.clone(),
        bus_v: f32::from(p.bus_volts_tenths()) / 10.0,
        temp_c: p.core_temperature.map(|t| div_round_i16(t, 10)),
        boot_count: p.boot_count,
        uptime_s: p.uptime_s,
        image_state: p.image_state.clone(),
        sequence_running: p.sequence_running,
        intended_state_lost: p.intended_state_lost,
        units: p
            .units
            .iter()
            .map(|u| UnitPayload {
                unit: u.unit,
                present: u.present,
                latched_off: u.latched_off,
                v: f32::from(u.volts) / 100.0,
                a: f32::from(u.amps_tenths()) / 10.0,
                w: u.watts_whole(),
                temp_c: div_round_i16(u.temperature, 10),
            })
            .collect(),
    }
}

/// Round a deci-degree reading to whole degrees.
fn div_round_i16(value: i16, by: i16) -> i16 {
    if value >= 0 {
        (value + by / 2) / by
    } else {
        -((-value + by / 2) / by)
    }
}

/// The topic tree of one device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Topics {
    base: String,
}

impl Topics {
    /// `<root>/<site>/<device>`.
    pub fn new(base: impl Into<String>) -> Self {
        Topics { base: base.into() }
    }

    /// The base.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// Retained status, with the last will on the same topic.
    pub fn status(&self) -> String {
        format!("{}/status", self.base)
    }

    /// Retained full state.
    pub fn state(&self) -> String {
        format!("{}/state", self.base)
    }

    /// Events.
    pub fn event(&self) -> String {
        format!("{}/event", self.base)
    }

    /// Retained crash record (ADR 0007 component 5): the same JSON as
    /// `GET /api/v1/crash`, republished on every broker connect and
    /// after every change, so a subscriber that arrives late still
    /// learns that the controller restarted on its own.
    pub fn crash(&self) -> String {
        format!("{}/crash", self.base)
    }

    /// Log lines.
    pub fn log(&self) -> String {
        format!("{}/log", self.base)
    }

    /// Inbound commands.
    pub fn cmd(&self) -> String {
        format!("{}/cmd", self.base)
    }

    /// Ack for one command id.
    pub fn ack(&self, id: &str) -> String {
        format!("{}/ack/{}", self.base, id)
    }

    /// Block-switch counters: out, not retained, every
    /// `switch.poll.counters_s` (ADR 0006 component 21).
    pub fn switch_counters(&self) -> String {
        self.switch_counters_of(crate::config::SwitchId::One)
    }

    /// The counters topic of one of the two switches: `.../switch/
    /// counters` and `.../switch2/counters` (ADR 0006 component 26).
    pub fn switch_counters_of(&self, which: crate::config::SwitchId) -> String {
        format!("{}/{}/counters", self.base, which.key())
    }
}
