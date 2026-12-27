//! Which node sits on which switch port, learned from the power
//! actions the controller itself makes (ADR 0006 component 22).
//!
//! It is a **check, not discovery**. The cabling statement is the
//! installer's: `switch.desired.ports[].node`. What this module does is
//! prove or contradict it, from evidence nothing else in the firmware
//! can produce: the controller is the only thing that knows when a
//! node's power changed, and the switch is the only thing that knows
//! when a port's link changed.
//!
//! ### How a binding is made
//!
//! Every node power action the controller makes (`on`, `off`, `cycle`,
//! `on_all` and the rail verbs) opens a window. A port whose link
//! appears, disappears or changes speed inside that window is the port
//! that node is cabled to: `{node, port, macs, since}`. The MACs come
//! from the switch's own table on that port, several of them kept (a
//! BMC on a shared NIC plus the PXE NIC); the switch cannot tell them
//! apart and the provider's scan decides which one booted.
//!
//! A node whose NIC keeps link while the host is off (standby, WoL, a
//! shared BMC) gives no link edge. For those, a **MAC that appears** on
//! a port after a power-on binds instead, which can take until the node
//! first sends a frame ([`T_MAC_MS`]).
//!
//! ### What it refuses to guess
//!
//! A wrong binding is worse than none: the metal provider would install
//! a machine into the wrong outlet's record. So a window binds only
//! when the evidence is unambiguous - one action in flight, naming one
//! node, and one port with an edge. Anything else (a staggered `on_all`
//! over several nodes, two actions overlapping, two ports moving at
//! once) binds nothing and is not held against the node either. The one
//! exception is the port the node is already bound to: when it is among
//! several moving ports, it is taken as the confirmation of what was
//! already known.
//!
//! The uplink and the controller's own port are never candidates: both
//! flap for reasons that have nothing to do with a node.
//!
//! ### What it reports
//!
//! - [`BindEvent::Bound`] and [`BindEvent::Moved`]: the map changed.
//! - [`BindEvent::Unbound`] after [`UNBOUND_AFTER`] power-ons of one
//!   node in a row that moved no port, while other nodes do bind: that
//!   node's cable is somewhere else, or nowhere.
//! - [`BindEvent::Mismatch`] when nothing has ever bound: the wrong
//!   switch, or a block cabled into another block's switch.
//! - [`BindEvent::NodeMismatch`] when a binding contradicts the
//!   installer's `node` label. This is the one the provider cares
//!   about: outlet, port and MAC either line up or the disagreement is
//!   on one screen.
//!
//! Everything here is pure and host-tested. The worker feeds it
//! observations and turns the events into the firmware's own.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::model::{MacEntry, Speed, SwitchDesired, SwitchState};
use super::obs::{SwitchBindingObs, SwitchObs};
use super::profile::Layout;
use crate::NodeId;
use crate::plane::command::{Command, FinishedJob, NodeCommand};

/// How far from a power action a link edge still counts as that
/// action's \[ms\].
///
/// The window is the action's own span (accepted to finished - a soft
/// `off` waits for the host) widened by this at both ends: the link can
/// drop before the job reports, and the stats poll is 5 s coarse.
pub const T_LINK_MS: u64 = 20_000;

/// How long after a power-on a MAC appearing on a port still counts as
/// that node's \[ms\].
///
/// Only used when no link edge answered the action, which is the
/// standby-link case. It has to outlast the node's firmware: nothing is
/// learned until the host sends its first frame, and a PXE DHCP is tens
/// of seconds after the rail.
pub const T_MAC_MS: u64 = 120_000;

/// Power-ons of one node in a row that move nothing before it counts as
/// unbound.
pub const UNBOUND_AFTER: u32 = 3;

/// MACs kept per binding. A node with a BMC on a shared NIC has two or
/// three; the rest would be a neighbour's frames on a mirrored port.
pub const MACS_PER_BINDING: usize = 4;

/// Windows open at once. Beyond this the oldest is dropped: it was
/// ambiguous anyway, since more than one action in flight binds
/// nothing.
const PENDING_MAX: usize = 8;

/// `(port, MAC)` pairs tracked with their first-seen time. A block has
/// 8 nodes plus the uplink; past this nothing new is tracked, so a
/// flooded table cannot grow the worker's heap.
const MACS_TRACKED: usize = 64;

/// What a power action does to a node's link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionKind {
    /// Ends with the rail up: `on`, `on_all`, `power_on`, `cycle`.
    Up,
    /// Ends with the rail or the host down: `off`, `power_off` and the
    /// `force_` verbs.
    Down,
}

/// One power action the controller made, as the binder is told about
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    /// The nodes it acted on. More than one (`on_all`) is ambiguous by
    /// construction and binds nothing.
    pub nodes: Vec<NodeId>,
    /// Which way.
    pub kind: ActionKind,
    /// When the controller accepted it \[monotonic ms\].
    pub from_ms: u64,
    /// When it ended \[monotonic ms\].
    pub to_ms: u64,
}

/// The power action a finished job was, or `None` when it was not one.
///
/// A job that did not succeed changed no power, so it is no evidence
/// and not held against the node either. `reset`, `press` and
/// `clear_latch` are left out on purpose: they do not take the rail
/// down, so a link edge around them says nothing certain.
pub fn action_of(job: &FinishedJob) -> Option<Action> {
    if !job.outcome.is_ok() {
        return None;
    }
    let Command::Node(node_cmd) = &job.command else {
        return None;
    };
    let kind = match node_cmd {
        NodeCommand::On { .. }
        | NodeCommand::OnAll { .. }
        | NodeCommand::PowerOn { .. }
        | NodeCommand::Cycle { .. } => ActionKind::Up,
        NodeCommand::Off { .. }
        | NodeCommand::ForceOff { .. }
        | NodeCommand::ForceButtonOff { .. }
        | NodeCommand::ForcePowerOff { .. }
        | NodeCommand::PowerOff { .. } => ActionKind::Down,
        NodeCommand::Reset { .. } | NodeCommand::Press { .. } | NodeCommand::ClearLatch { .. } => {
            return None;
        }
    };
    let nodes = node_cmd.nodes();
    if nodes.is_empty() {
        return None;
    }
    Some(Action {
        nodes,
        kind,
        from_ms: job.submitted_ms,
        to_ms: job.finished_ms.max(job.submitted_ms),
    })
}

/// What proved a binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundBy {
    /// The port's link moved with the action.
    Link,
    /// The port's link did not move, but a MAC appeared there after
    /// the power-on.
    Mac,
}

impl BoundBy {
    /// Wire name, as the state and the events carry it.
    pub const fn as_str(&self) -> &'static str {
        match self {
            BoundBy::Link => "link",
            BoundBy::Mac => "mac",
        }
    }
}

/// One proven node-to-port binding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    /// The node, as the controller numbers its outlets.
    pub node: NodeId,
    /// The switch port it is cabled to, 1-based.
    pub port: u8,
    /// The MACs the switch has on that port, at most
    /// [`MACS_PER_BINDING`].
    pub macs: Vec<String>,
    /// When it was bound \[monotonic ms\].
    pub since_ms: u64,
    /// What proved it.
    pub by: BoundBy,
}

/// What the binder learned, for the worker to publish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BindEvent {
    /// A node was bound to a port for the first time.
    Bound {
        /// The node.
        node: NodeId,
        /// The port.
        port: u8,
        /// What proved it.
        by: BoundBy,
    },
    /// A bound node turned up on another port: the cable moved.
    Moved {
        /// The node.
        node: NodeId,
        /// The port it was on.
        from: u8,
        /// The port it is on now.
        to: u8,
    },
    /// [`UNBOUND_AFTER`] power-ons of this node moved no port, while
    /// other nodes do bind.
    Unbound {
        /// The node.
        node: NodeId,
    },
    /// No node has ever bound: the wrong switch, or a block cabled
    /// into another block's switch.
    Mismatch,
    /// A binding contradicts the installer's `node` label.
    NodeMismatch {
        /// The node the power action proved.
        node: NodeId,
        /// The port it proved.
        port: u8,
        /// The node `desired` puts on that port, if any.
        labelled_node: Option<NodeId>,
        /// The port `desired` puts that node on, if any.
        labelled_port: Option<u8>,
    },
}

impl BindEvent {
    /// The event name the firmware publishes this as.
    pub const fn what(&self) -> &'static str {
        match self {
            BindEvent::Bound { .. } => "switch_node_bound",
            BindEvent::Moved { .. } => "switch_node_moved",
            BindEvent::Unbound { .. } => "switch_node_unbound",
            BindEvent::Mismatch => "switch_mismatch",
            BindEvent::NodeMismatch { .. } => "switch_node_mismatch",
        }
    }

    /// The port the event is about, when it is about one.
    pub const fn port(&self) -> Option<u8> {
        match self {
            BindEvent::Bound { port, .. } | BindEvent::NodeMismatch { port, .. } => Some(*port),
            BindEvent::Moved { to, .. } => Some(*to),
            BindEvent::Unbound { .. } | BindEvent::Mismatch => None,
        }
    }

    /// The node the event is about, when it is about one.
    pub const fn node(&self) -> Option<NodeId> {
        match self {
            BindEvent::Bound { node, .. }
            | BindEvent::Moved { node, .. }
            | BindEvent::Unbound { node }
            | BindEvent::NodeMismatch { node, .. } => Some(*node),
            BindEvent::Mismatch => None,
        }
    }

    /// The `detail` field, read by a human and parsed by nothing.
    pub fn detail(&self) -> Option<String> {
        match self {
            BindEvent::Bound { node, port, by } => Some(format!(
                "node {node} is on port {port} ({} edge)",
                by.as_str()
            )),
            BindEvent::Moved { node, from, to } => {
                Some(format!("node {node} moved from port {from} to port {to}"))
            }
            BindEvent::Unbound { node } => Some(format!(
                "{UNBOUND_AFTER} power-ons of node {node} moved no port while others bound"
            )),
            BindEvent::Mismatch => Some(String::from(
                "no node bound after three power actions: wrong switch, or cabled into another \
                 block",
            )),
            BindEvent::NodeMismatch {
                node,
                port,
                labelled_node,
                labelled_port,
            } => {
                let label = match labelled_node {
                    Some(other) => format!("desired says node {other} is on port {port}"),
                    None => format!("desired names no node on port {port}"),
                };
                let where_ = match labelled_port {
                    Some(p) => format!("and node {node} on port {p}"),
                    None => format!("and no port for node {node}"),
                };
                Some(format!("power proved node {node} on port {port}; {label} {where_}"))
            }
        }
    }
}

/// One port's link, as the binder compares them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortLink {
    /// Port number, 1-based.
    pub port: u8,
    /// Link state.
    pub link: bool,
    /// Negotiated speed while the link is up, the configured one
    /// otherwise.
    pub speed: Speed,
}

/// The link state of every port the switch reported, in the layout's
/// order: what [`Binder::observe`] compares against what it saw last.
pub fn links_of(layout: &Layout, state: &SwitchState) -> Vec<PortLink> {
    let mut out: Vec<PortLink> = Vec::new();
    for port in 1..=layout.ports {
        let Some(stats) = state.stats_port(port) else {
            continue;
        };
        let link = stats.link;
        let speed = state
            .port(port)
            .map(|p| if link { p.speed_actual } else { p.speed })
            .unwrap_or_default();
        out.push(PortLink { port, link, speed });
    }
    out
}

/// What the switch looks like right now, as the worker hands it over.
pub struct View<'a> {
    /// Every port's link and speed ([`links_of`]).
    pub links: &'a [PortLink],
    /// The MAC table as it was last walked.
    pub macs: &'a [MacEntry],
    /// Ports that never bind: the uplink and the controller's own port.
    pub ignore: &'a [u8],
    /// The installer's cabling statement, which the bindings are
    /// checked against.
    pub desired: &'a SwitchDesired,
}

/// One port's link as it was last seen, and when it last moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Seen {
    port: u8,
    link: bool,
    speed: Speed,
    /// Monotonic ms of the last link or speed change; 0 for a port that
    /// has not moved since the binder started.
    edge_ms: u64,
}

/// One MAC on one port, and when it first showed up there.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MacSeen {
    port: u8,
    mac: String,
    /// Monotonic ms when it first appeared on this port; 0 for what was
    /// already in the table when the binder started.
    since_ms: u64,
}

/// A power action whose window is still open.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    nodes: Vec<NodeId>,
    kind: ActionKind,
    from_ms: u64,
    to_ms: u64,
}

/// Whether a window is done with.
enum Verdict {
    /// Keep waiting: the window is not over.
    Wait,
    /// Judged, drop it.
    Done,
}

/// The node-to-port map of one switch, and how it is kept.
///
/// In RAM only: it is rebuilt by normal operation and never
/// configured. A new switch at the same section, or a switch that went
/// away, starts over ([`Binder::reset`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Binder {
    /// What is proven, lowest node first.
    bindings: Vec<Binding>,
    /// Link state per port with the time of its last edge.
    ports: Vec<Seen>,
    /// MACs per port with the time they appeared.
    macs: Vec<MacSeen>,
    /// Windows still open.
    pending: Vec<Pending>,
    /// Power-ons in a row that moved nothing, per node.
    misses: Vec<(NodeId, u32)>,
    /// Nodes already reported unbound, so it is said once.
    unbound: Vec<NodeId>,
    /// Ports whose binding contradicts the label, ascending.
    disagree: Vec<u8>,
    /// True once anything bound, which is what tells a single node's
    /// bad cable from the wrong switch.
    ever_bound: bool,
    /// True once [`BindEvent::Mismatch`] was reported.
    mismatch_said: bool,
    /// False until the first observation: what the table held then is
    /// not an edge and not a MAC that appeared.
    seeded: bool,
}

impl Binder {
    /// An empty map.
    pub fn new() -> Self {
        Binder::default()
    }

    /// Forget everything: another switch at this section, or this one
    /// gone.
    pub fn reset(&mut self) {
        *self = Binder::new();
    }

    /// Drop the open windows and the link history, keeping the map.
    ///
    /// For a switch that stopped answering: the edges it did not report
    /// are not a node's fault, so no window may expire into a miss on
    /// stale observations.
    pub fn forget_pending(&mut self) {
        self.pending.clear();
        self.ports.clear();
        self.macs.clear();
        self.seeded = false;
    }

    /// What is proven, lowest node first.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The ports whose binding contradicts the `node` label,
    /// ascending.
    pub fn disagreeing_ports(&self) -> &[u8] {
        &self.disagree
    }

    /// The port this node was proven to be on.
    pub fn port_of_node(&self, node: NodeId) -> Option<u8> {
        self.bindings.iter().find(|b| b.node == node).map(|b| b.port)
    }

    /// The node this port was proven to carry.
    pub fn node_on_port(&self, port: u8) -> Option<NodeId> {
        self.bindings.iter().find(|b| b.port == port).map(|b| b.node)
    }

    /// The nodes that are bound, lowest first.
    pub fn bound_nodes(&self) -> Vec<NodeId> {
        self.bindings.iter().map(|b| b.node).collect()
    }

    /// Note a power action the controller made. Its window opens now.
    pub fn action(&mut self, action: Action) {
        if action.nodes.is_empty() {
            return;
        }
        if self.pending.len() >= PENDING_MAX {
            self.pending.remove(0);
        }
        self.pending.push(Pending {
            nodes: action.nodes,
            kind: action.kind,
            from_ms: action.from_ms,
            to_ms: action.to_ms,
        });
    }

    /// Take a fresh look at the switch: record the edges, close the
    /// windows that are over, and say what changed.
    ///
    /// Called after every stats or MAC read, and on the idle tick: a
    /// window has to be able to expire without a further observation.
    pub fn observe(&mut self, now_ms: u64, view: &View<'_>) -> Vec<BindEvent> {
        let mut events: Vec<BindEvent> = Vec::new();
        self.track_links(now_ms, view);
        self.track_macs(now_ms, view);
        self.seeded = true;

        // One action in flight is the only case that can be
        // attributed, and that is decided over the whole pass: two
        // windows open means neither binds.
        let alone = self.pending.len() == 1;
        let pending = core::mem::take(&mut self.pending);
        let mut keep: Vec<Pending> = Vec::new();
        for p in pending {
            match self.judge(&p, alone, now_ms, view, &mut events) {
                Verdict::Wait => keep.push(p),
                Verdict::Done => {}
            }
        }
        self.pending = keep;
        self.check_labels(view.desired, &mut events);
        events
    }

    /// Fill `state.switch` with what is proven (ADR 0006 component
    /// 22): the per-port `bound_node`, the `bindings` list and the
    /// ports that contradict their label.
    pub fn apply(&self, obs: &mut SwitchObs) {
        for port in obs.ports.iter_mut() {
            port.bound_node = self.node_on_port(port.port);
        }
        obs.bindings = self
            .bindings
            .iter()
            .map(|b| SwitchBindingObs {
                node: b.node,
                port: b.port,
                macs: b.macs.clone(),
                since_ms: b.since_ms,
                by: String::from(b.by.as_str()),
            })
            .collect();
        obs.node_mismatch = self.disagree.clone();
    }

    // -----------------------------------------------------------------
    // Observations
    // -----------------------------------------------------------------

    fn track_links(&mut self, now_ms: u64, view: &View<'_>) {
        for link in view.links {
            match self.ports.iter_mut().find(|s| s.port == link.port) {
                Some(seen) => {
                    if seen.link != link.link || seen.speed != link.speed {
                        seen.link = link.link;
                        seen.speed = link.speed;
                        seen.edge_ms = now_ms;
                    }
                }
                None => self.ports.push(Seen {
                    port: link.port,
                    link: link.link,
                    speed: link.speed,
                    // What a port reads as the first time it is seen is
                    // not an edge.
                    edge_ms: 0,
                }),
            }
        }
    }

    fn track_macs(&mut self, now_ms: u64, view: &View<'_>) {
        // An empty table is a walk that did not happen, not a switch
        // that forgot everything: leaving it alone keeps the
        // first-seen times across a failed read.
        if view.macs.is_empty() {
            return;
        }
        let fresh = if self.seeded { now_ms } else { 0 };
        let mut next: Vec<MacSeen> = Vec::new();
        for entry in view.macs {
            let Some(port) = entry.port else {
                // The switch's own CPU port: no node there.
                continue;
            };
            if view.ignore.contains(&port) {
                continue;
            }
            let since_ms = self
                .macs
                .iter()
                .find(|m| m.port == port && m.mac == entry.mac)
                .map_or(fresh, |m| m.since_ms);
            if next.len() >= MACS_TRACKED {
                break;
            }
            next.push(MacSeen {
                port,
                mac: entry.mac.clone(),
                since_ms,
            });
        }
        self.macs = next;
    }

    // -----------------------------------------------------------------
    // Judging one window
    // -----------------------------------------------------------------

    fn judge(
        &mut self,
        p: &Pending,
        alone: bool,
        now_ms: u64,
        view: &View<'_>,
        events: &mut Vec<BindEvent>,
    ) -> Verdict {
        let link_until = p.to_ms.saturating_add(T_LINK_MS);
        if now_ms < link_until {
            return Verdict::Wait;
        }
        // More than one action in flight, or one action over several
        // nodes (a staggered `on_all`): no port edge can be
        // attributed, and nothing is held against the nodes either.
        if !alone || p.nodes.len() != 1 {
            return Verdict::Done;
        }
        let node = p.nodes[0];
        let since = p.from_ms.saturating_sub(T_LINK_MS);

        let edges: Vec<u8> = self
            .ports
            .iter()
            .filter(|s| s.edge_ms != 0 && s.edge_ms >= since && s.edge_ms <= link_until)
            .map(|s| s.port)
            .filter(|port| !view.ignore.contains(port))
            .collect();
        if !edges.is_empty() {
            let port = if edges.len() == 1 {
                Some(edges[0])
            } else {
                // Several ports moved: only the one this node is
                // already on can be told from the rest, and that is a
                // confirmation, not a new claim.
                self.port_of_node(node).filter(|p| edges.contains(p))
            };
            if let Some(port) = port {
                self.bind(node, port, BoundBy::Link, now_ms, view, events);
            }
            // Edges were seen either way, so this action is evidence
            // of a working switch and no miss for the node.
            return Verdict::Done;
        }

        // No link edge. A NIC that keeps link while the host is off
        // gives none, so a MAC that appears after a power-on binds
        // instead - which waits for the host's first frame.
        if p.kind == ActionKind::Up {
            let ports: Vec<u8> = self.ports_with_new_macs(p, now_ms, view);
            if ports.len() == 1 {
                self.bind(node, ports[0], BoundBy::Mac, now_ms, view, events);
                return Verdict::Done;
            }
            if ports.len() > 1 {
                return Verdict::Done;
            }
            if now_ms < p.to_ms.saturating_add(T_MAC_MS) {
                return Verdict::Wait;
            }
        } else {
            // A power-down that moved no port is the standby-link case
            // and proves nothing either way.
            return Verdict::Done;
        }

        self.miss(node, events);
        Verdict::Done
    }

    /// The ports that learned a MAC inside this action's window.
    fn ports_with_new_macs(&self, p: &Pending, now_ms: u64, view: &View<'_>) -> Vec<u8> {
        let since = p.from_ms.saturating_sub(T_LINK_MS);
        let until = now_ms.min(p.to_ms.saturating_add(T_MAC_MS));
        let mut ports: Vec<u8> = Vec::new();
        for mac in &self.macs {
            if mac.since_ms == 0 || mac.since_ms < since || mac.since_ms > until {
                continue;
            }
            if view.ignore.contains(&mac.port) || ports.contains(&mac.port) {
                continue;
            }
            ports.push(mac.port);
        }
        ports
    }

    // -----------------------------------------------------------------
    // The map
    // -----------------------------------------------------------------

    fn bind(
        &mut self,
        node: NodeId,
        port: u8,
        by: BoundBy,
        now_ms: u64,
        view: &View<'_>,
        events: &mut Vec<BindEvent>,
    ) {
        let macs: Vec<String> = view
            .macs
            .iter()
            .filter(|e| e.port == Some(port))
            .map(|e| e.mac.clone())
            .take(MACS_PER_BINDING)
            .collect();
        match self.bindings.iter().position(|b| b.node == node) {
            Some(i) if self.bindings[i].port == port => {
                // The same port again: refresh what the table holds and
                // leave `since` alone, it is when the cable was proven.
                self.bindings[i].macs = macs;
            }
            Some(i) => {
                let from = self.bindings[i].port;
                self.bindings[i] = Binding {
                    node,
                    port,
                    macs,
                    since_ms: now_ms,
                    by,
                };
                events.push(BindEvent::Moved {
                    node,
                    from,
                    to: port,
                });
            }
            None => {
                self.bindings.push(Binding {
                    node,
                    port,
                    macs,
                    since_ms: now_ms,
                    by,
                });
                events.push(BindEvent::Bound { node, port, by });
            }
        }
        // One node per port: whoever else claimed it was wrong, or the
        // cables were swapped, and that node binds again on its next
        // power action.
        self.bindings.retain(|b| b.node == node || b.port != port);
        self.bindings.sort_unstable_by_key(|b| b.node);
        self.ever_bound = true;
        self.misses.retain(|(n, _)| *n != node);
        self.unbound.retain(|n| *n != node);
    }

    fn miss(&mut self, node: NodeId, events: &mut Vec<BindEvent>) {
        let misses = match self.misses.iter_mut().find(|(n, _)| *n == node) {
            Some(entry) => {
                entry.1 = entry.1.saturating_add(1);
                entry.1
            }
            None => {
                self.misses.push((node, 1));
                1
            }
        };
        if misses < UNBOUND_AFTER {
            return;
        }
        if !self.ever_bound {
            // Nothing has ever bound on this switch, so it is not this
            // node's cable that is wrong.
            if !self.mismatch_said {
                self.mismatch_said = true;
                events.push(BindEvent::Mismatch);
            }
            return;
        }
        if !self.unbound.contains(&node) {
            self.unbound.push(node);
            events.push(BindEvent::Unbound { node });
        }
    }

    /// Compare what was proven with what the installer wrote, and say
    /// so once per port.
    fn check_labels(&mut self, desired: &SwitchDesired, events: &mut Vec<BindEvent>) {
        let mut bad: Vec<u8> = Vec::new();
        for b in &self.bindings {
            let labelled_node = desired.node_of_port(b.port);
            let labelled_port = desired.port_of_node(b.node);
            if labelled_node == Some(b.node) {
                continue;
            }
            if labelled_node.is_none() && labelled_port.is_none() {
                // The document says nothing about this port or this
                // node, so there is nothing to contradict.
                continue;
            }
            bad.push(b.port);
            if !self.disagree.contains(&b.port) {
                events.push(BindEvent::NodeMismatch {
                    node: b.node,
                    port: b.port,
                    labelled_node,
                    labelled_port,
                });
            }
        }
        bad.sort_unstable();
        self.disagree = bad;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::switch::model::{DesiredPort, PortCfg, PortStats};
    use alloc::vec;

    /// Ports 1-3 plus the uplink, every one of them up at 1G.
    fn links(up: &[u8]) -> Vec<PortLink> {
        (1..=4u8)
            .map(|port| PortLink {
                port,
                link: up.contains(&port),
                speed: if up.contains(&port) {
                    Speed::G1
                } else {
                    Speed::Auto
                },
            })
            .collect()
    }

    fn mac(port: u8, mac: &str) -> MacEntry {
        MacEntry {
            mac: String::from(mac),
            is_static: false,
            port: Some(port),
            vlan: 1,
        }
    }

    fn desired(pairs: &[(u8, u8)]) -> SwitchDesired {
        SwitchDesired {
            ports: pairs
                .iter()
                .map(|(port, node)| DesiredPort {
                    port: *port,
                    node: Some(*node),
                    ..DesiredPort::default()
                })
                .collect(),
            ..SwitchDesired::default()
        }
    }

    struct Bench {
        binder: Binder,
        ignore: Vec<u8>,
        desired: SwitchDesired,
        macs: Vec<MacEntry>,
    }

    impl Bench {
        fn new() -> Self {
            Bench {
                binder: Binder::new(),
                // The uplink, as a block's switch has one.
                ignore: vec![4],
                desired: SwitchDesired::default(),
                macs: Vec::new(),
            }
        }

        fn see(&mut self, now_ms: u64, up: &[u8]) -> Vec<BindEvent> {
            let links = links(up);
            let view = View {
                links: &links,
                macs: &self.macs,
                ignore: &self.ignore,
                desired: &self.desired,
            };
            self.binder.observe(now_ms, &view)
        }

        fn act(&mut self, nodes: &[NodeId], kind: ActionKind, at_ms: u64) {
            self.binder.action(Action {
                nodes: nodes.to_vec(),
                kind,
                from_ms: at_ms,
                to_ms: at_ms,
            });
        }
    }

    #[test]
    fn a_link_that_appears_with_the_power_on_binds_the_node() {
        let mut b = Bench::new();
        b.desired = desired(&[(2, 7)]);
        // Nothing up but the uplink.
        assert!(b.see(1_000, &[4]).is_empty());
        b.act(&[7], ActionKind::Up, 2_000);
        // The node's port comes up 3 s later.
        assert!(
            b.see(5_000, &[2, 4]).is_empty(),
            "the window is still open, nothing is said yet"
        );
        let events = b.see(30_000, &[2, 4]);
        assert_eq!(
            events,
            vec![BindEvent::Bound {
                node: 7,
                port: 2,
                by: BoundBy::Link
            }]
        );
        assert_eq!(b.binder.port_of_node(7), Some(2));
        assert_eq!(b.binder.node_on_port(2), Some(7));
        assert_eq!(b.binder.bindings()[0].since_ms, 30_000);
        assert!(
            b.binder.disagreeing_ports().is_empty(),
            "it is the port desired names"
        );
        assert_eq!(events[0].what(), "switch_node_bound");
        assert_eq!(events[0].port(), Some(2));
        assert_eq!(events[0].node(), Some(7));
    }

    #[test]
    fn a_link_that_disappears_with_the_power_off_binds_it_too() {
        let mut b = Bench::new();
        b.see(1_000, &[1, 2, 4]);
        b.act(&[3], ActionKind::Down, 2_000);
        b.see(4_000, &[1, 4]);
        assert_eq!(
            b.see(40_000, &[1, 4]),
            vec![BindEvent::Bound {
                node: 3,
                port: 2,
                by: BoundBy::Link
            }]
        );
    }

    #[test]
    fn the_uplink_is_never_a_candidate() {
        let mut b = Bench::new();
        b.see(1_000, &[1]);
        b.act(&[5], ActionKind::Up, 2_000);
        // Only the uplink flapped: no candidate, and with no MAC
        // appearing the action is a miss rather than a binding.
        b.see(4_000, &[1, 4]);
        assert!(b.see(200_000, &[1, 4]).is_empty());
        assert!(b.binder.bindings().is_empty());
    }

    #[test]
    fn two_ports_at_once_bind_nothing() {
        let mut b = Bench::new();
        b.see(1_000, &[4]);
        b.act(&[1], ActionKind::Up, 2_000);
        // The node's port and a neighbour's came up together: there is
        // no telling which is the node.
        b.see(5_000, &[1, 2, 4]);
        assert!(b.see(40_000, &[1, 2, 4]).is_empty());
        assert!(b.binder.bindings().is_empty());
    }

    #[test]
    fn a_staggered_on_all_over_several_nodes_binds_nothing() {
        let mut b = Bench::new();
        b.see(1_000, &[4]);
        b.act(&[1, 2, 3], ActionKind::Up, 2_000);
        b.see(6_000, &[1, 2, 3, 4]);
        assert!(b.see(40_000, &[1, 2, 3, 4]).is_empty());
        assert!(b.binder.bindings().is_empty());
    }

    #[test]
    fn two_actions_in_flight_bind_nothing() {
        let mut b = Bench::new();
        b.see(1_000, &[4]);
        b.act(&[1], ActionKind::Up, 2_000);
        b.act(&[2], ActionKind::Up, 3_000);
        b.see(8_000, &[1, 2, 4]);
        assert!(b.see(40_000, &[1, 2, 4]).is_empty());
        assert!(b.binder.bindings().is_empty());
    }

    #[test]
    fn a_mac_that_appears_after_the_power_on_binds_a_node_that_keeps_link() {
        let mut b = Bench::new();
        b.macs = vec![mac(1, "52:54:00:11:11:11")];
        // Port 1 has link while the host is off: a shared BMC NIC.
        b.see(1_000, &[1, 4]);
        b.act(&[6], ActionKind::Up, 2_000);
        // No link edge at all, and 20 s on nothing is said: the MAC
        // watch is still open.
        assert!(b.see(30_000, &[1, 4]).is_empty());
        // The host boots and its PXE NIC sends a frame.
        b.macs.push(mac(1, "52:54:00:22:22:22"));
        let events = b.see(60_000, &[1, 4]);
        assert_eq!(
            events,
            vec![BindEvent::Bound {
                node: 6,
                port: 1,
                by: BoundBy::Mac
            }]
        );
        let binding = &b.binder.bindings()[0];
        assert_eq!(
            binding.macs,
            vec![
                String::from("52:54:00:11:11:11"),
                String::from("52:54:00:22:22:22")
            ],
            "both MACs on the port are kept: the switch cannot tell them apart"
        );
        assert_eq!(binding.by, BoundBy::Mac);
    }

    #[test]
    fn three_power_ons_that_move_nothing_report_the_node_unbound() {
        let mut b = Bench::new();
        b.see(1_000, &[4]);
        // One node binds, so the switch itself is clearly the right
        // one.
        b.act(&[1], ActionKind::Up, 2_000);
        b.see(5_000, &[1, 4]);
        assert_eq!(b.see(30_000, &[1, 4]).len(), 1);

        // Node 8 is cabled nowhere: three power-ons, no edge, no MAC.
        let mut at = 100_000;
        for round in 0..3 {
            b.act(&[8], ActionKind::Up, at);
            let events = b.see(at + T_MAC_MS + 1_000, &[1, 4]);
            at += 300_000;
            if round < 2 {
                assert!(events.is_empty(), "round {round} says nothing yet");
            } else {
                assert_eq!(events, vec![BindEvent::Unbound { node: 8 }]);
                assert_eq!(events[0].what(), "switch_node_unbound");
            }
        }
        // Said once, not on every action after that.
        b.act(&[8], ActionKind::Up, at);
        assert!(b.see(at + T_MAC_MS + 1_000, &[1, 4]).is_empty());
    }

    #[test]
    fn nothing_binding_at_all_is_the_wrong_switch() {
        let mut b = Bench::new();
        b.see(1_000, &[1, 2, 4]);
        let mut at = 10_000;
        let mut said: Vec<BindEvent> = Vec::new();
        for _ in 0..3 {
            b.act(&[1], ActionKind::Up, at);
            said.extend(b.see(at + T_MAC_MS + 1_000, &[1, 2, 4]));
            at += 300_000;
        }
        assert_eq!(said, vec![BindEvent::Mismatch]);
        assert_eq!(said[0].what(), "switch_mismatch");
        assert_eq!(said[0].node(), None);
    }

    #[test]
    fn a_binding_that_contradicts_the_label_is_reported_once() {
        let mut b = Bench::new();
        // The installer says node 7 is on port 3; the power action
        // proves it is on port 2.
        b.desired = desired(&[(3, 7)]);
        b.see(1_000, &[4]);
        b.act(&[7], ActionKind::Up, 2_000);
        b.see(5_000, &[2, 4]);
        let events = b.see(30_000, &[2, 4]);
        assert_eq!(events.len(), 2, "the binding and the disagreement");
        assert_eq!(
            events[1],
            BindEvent::NodeMismatch {
                node: 7,
                port: 2,
                labelled_node: None,
                labelled_port: Some(3),
            }
        );
        assert_eq!(events[1].what(), "switch_node_mismatch");
        assert_eq!(b.binder.disagreeing_ports(), [2]);
        // Not said again on the next look.
        assert!(b.see(35_000, &[2, 4]).is_empty());

        // Another node's label on the proven port is the swapped-cable
        // case, and it is the same report.
        let mut c = Bench::new();
        c.desired = desired(&[(2, 1), (1, 2)]);
        c.see(1_000, &[4]);
        c.act(&[1], ActionKind::Up, 2_000);
        c.see(5_000, &[1, 4]);
        let events = c.see(30_000, &[1, 4]);
        assert_eq!(
            events[1],
            BindEvent::NodeMismatch {
                node: 1,
                port: 1,
                labelled_node: Some(2),
                labelled_port: Some(2),
            }
        );
    }

    #[test]
    fn an_unlabelled_port_contradicts_nothing() {
        let mut b = Bench::new();
        b.see(1_000, &[4]);
        b.act(&[7], ActionKind::Up, 2_000);
        b.see(5_000, &[2, 4]);
        let events = b.see(30_000, &[2, 4]);
        assert_eq!(events.len(), 1, "only the binding");
        assert!(b.binder.disagreeing_ports().is_empty());
    }

    #[test]
    fn a_cable_that_moved_is_reported_as_a_move() {
        let mut b = Bench::new();
        b.see(1_000, &[4]);
        b.act(&[2], ActionKind::Up, 2_000);
        b.see(5_000, &[1, 4]);
        assert_eq!(b.see(30_000, &[1, 4]).len(), 1);

        // Someone re-cabled it to port 3.
        b.act(&[2], ActionKind::Down, 100_000);
        b.see(102_000, &[1, 3, 4]);
        b.act(&[2], ActionKind::Up, 200_000);
        b.see(202_000, &[1, 4]);
        let events = b.see(230_000, &[1, 4]);
        assert_eq!(
            events,
            vec![BindEvent::Moved {
                node: 2,
                from: 1,
                to: 3
            }],
            "port 3 went down with the power-off, then port 1 is stale"
        );
    }

    #[test]
    fn the_port_already_bound_wins_when_several_move() {
        let mut b = Bench::new();
        b.see(1_000, &[1, 4]);
        b.act(&[5], ActionKind::Up, 2_000);
        b.see(5_000, &[1, 2, 4]);
        assert_eq!(b.see(30_000, &[1, 2, 4]).len(), 1);
        assert_eq!(b.binder.port_of_node(5), Some(2));

        // The node is cycled and a neighbour's port drops at the same
        // time: the binding it already has is the one that can be told
        // from the rest, so it is confirmed and nothing is said.
        b.act(&[5], ActionKind::Up, 100_000);
        b.see(110_000, &[4]);
        assert!(b.see(125_000, &[4]).is_empty());
        assert_eq!(b.binder.port_of_node(5), Some(2), "unchanged");
    }

    #[test]
    fn a_switch_that_went_away_expires_no_window() {
        let mut b = Bench::new();
        b.see(1_000, &[1, 4]);
        b.act(&[3], ActionKind::Up, 2_000);
        b.binder.forget_pending();
        assert!(b.see(400_000, &[1, 4]).is_empty());
        assert!(b.binder.bindings().is_empty(), "and nothing was proven");
    }

    #[test]
    fn the_map_goes_into_the_published_state() {
        let mut b = Bench::new();
        b.macs = vec![mac(2, "52:54:00:44:C5:3E")];
        b.desired = desired(&[(3, 7)]);
        b.see(1_000, &[4]);
        b.act(&[7], ActionKind::Up, 2_000);
        b.see(5_000, &[2, 4]);
        b.see(30_000, &[2, 4]);

        let state = SwitchState {
            ports: vec![PortCfg {
                port: 2,
                enabled: true,
                duplex: crate::switch::model::Duplex::Auto,
                duplex_actual: crate::switch::model::Duplex::Full,
                speed: Speed::Auto,
                speed_actual: Speed::G1,
                flow: false,
                flow_actual: false,
            }],
            stats: vec![PortStats {
                port: 2,
                enabled: true,
                link: true,
                ..PortStats::default()
            }],
            macs: b.macs.clone(),
            ..SwitchState::default()
        };
        let mut obs = SwitchObs::of_state(Layout::widest(), &state, &b.desired);
        b.binder.apply(&mut obs);
        assert_eq!(obs.port(2).and_then(|p| p.bound_node), Some(7));
        assert_eq!(obs.bindings.len(), 1);
        assert_eq!(obs.bindings[0].node, 7);
        assert_eq!(obs.bindings[0].port, 2);
        assert_eq!(obs.bindings[0].by, "link");
        assert_eq!(obs.bindings[0].macs, vec![String::from("52:54:00:44:C5:3E")]);
        assert_eq!(obs.node_mismatch, vec![2], "desired says node 7 is on 3");

        // The JSON leaves out what is empty, so a controller that has
        // proven nothing publishes what it always did.
        let empty = SwitchObs::of_state(Layout::widest(), &state, &b.desired);
        let json = serde_json::to_string(&empty).expect("serialise");
        assert!(!json.contains("bindings"), "{json}");
        assert!(!json.contains("bound_node"), "{json}");
        assert!(!json.contains("node_mismatch"), "{json}");
    }

    #[test]
    fn the_link_edge_may_come_before_the_job_reports() {
        // A soft `off` waits for the host, so the link can be long gone
        // by the time the job ends. The window is the action's own span
        // widened at both ends.
        let mut b = Bench::new();
        b.see(1_000, &[1, 4]);
        b.binder.action(Action {
            nodes: vec![3],
            kind: ActionKind::Down,
            from_ms: 2_000,
            to_ms: 62_000,
        });
        // The link drops 10 s in, the job only finishes at 62 s.
        b.see(12_000, &[4]);
        assert!(b.see(60_000, &[4]).is_empty(), "the job is still running");
        assert_eq!(
            b.see(83_000, &[4]),
            vec![BindEvent::Bound {
                node: 3,
                port: 1,
                by: BoundBy::Link
            }]
        );
    }

    #[test]
    fn only_the_power_verbs_are_evidence() {
        use crate::plane::command::{JobOutcome, NodeCommand};

        fn job(command: Command, outcome: JobOutcome) -> FinishedJob {
            FinishedJob {
                id: 1,
                command,
                outcome,
                code: None,
                submitted_ms: 1_000,
                finished_ms: 2_000,
                rail_cut: false,
                latched: None,
                no_host_light: false,
                already_off: false,
            }
        }

        let on = job(Command::Node(NodeCommand::on(3)), JobOutcome::Done);
        let action = action_of(&on).expect("an `on` is evidence");
        assert_eq!(action.kind, ActionKind::Up);
        assert_eq!(action.nodes, vec![3]);
        assert_eq!((action.from_ms, action.to_ms), (1_000, 2_000));

        assert_eq!(
            action_of(&job(Command::Node(NodeCommand::off(3)), JobOutcome::Done))
                .map(|a| a.kind),
            Some(ActionKind::Down)
        );
        assert!(
            action_of(&job(
                Command::Node(NodeCommand::Reset { node: 3 }),
                JobOutcome::Done
            ))
            .is_none(),
            "a reset does not take the rail down, so an edge proves nothing"
        );
        assert!(
            action_of(&job(Command::Node(NodeCommand::on(3)), JobOutcome::Absent)).is_none(),
            "a job that did not run changed no power"
        );
    }
}
