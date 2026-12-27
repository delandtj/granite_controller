# Ontology: the bridge between Granite and the metal provider

How the concepts of [granite.md](granite.md) and
[metal-provider.md](metal-provider.md) map onto each other. This is the
file to read first for integration work. Left column words are the
provider's concepts, right column words are Granite's; both are used
with the meaning their own file gives them.

The contract in prose is the Granite book, part "Integrating":
`granite:site/src/integrating/overview.md`,
`granite:site/src/integrating/power-driver.md`,
`granite:site/src/integrating/switch.md`,
`granite:site/src/integrating/site-network.md`,
`granite:site/src/integrating/metal-provider.md`.
The driver is `metal:crates/my_granite_pdu_lib/src/client.rs`, used from
`metal:crates/my_provider_compute_metal_server/src/pdu.rs`.

## The mapping in one paragraph

A Granite **Controller** is a **Power source** of kind `granite`. A
Granite **Node** is an **Outlet**, and its node id is the outlet
number. The provider's **Machine** is what Granite calls the **Host**
of that node. The provider's **Feed** (outlet feeds machine) is the
same fact as Granite's **Port label** and **Port binding**, seen from
the other side. A provider **Power request** becomes one Granite
**Command**; its result is that command's **Outcome**. Everything below
the node id, and the block switch, stays the controller's.

## Concept map

| Provider | Granite | Rule |
|---|---|---|
| Power source, kind `granite` | Controller | One to one. |
| Power source identity (MAC) | `mac` in `GET /id` | Same value. The device id (`granite-b4499b`) is the natural display name. |
| Power source address | The controller's address on the management VLAN | Reached through the router; the provider's LAN scan does not find it, so it is added by hand. |
| Credential profile for kind `granite` | API token | One value for all controllers, installed on each under one name with `PUT /api/v1/security/tokens/<name>`. |
| (stored with the power source) | Certificate pin | Read from `GET /id` when the power source is added; a different certificate later is refused. |
| Reachable | `GET /id` answers with `v` = 1 | Proves the device, not the token. |
| Credentials accepted | `GET /api/v1/nodes` answers 200 | 401 = wrong token; 403 = controller not set up. |
| Outlet | Node | One to one, for present nodes only. |
| Outlet number | Node id, 1..64 | Same number. Never a slot, never a position in an array. |
| Outlet does not exist | Node not present | Not an error. |
| Outlet state (observed) | Rail (`power`) | See the state map. |
| Machine | Host | The controller knows the host only as "the host of node N"; the provider knows it by MAC. |
| Machine is running | `host` | The provider has no such concept today; `host` is extra knowledge a strip cannot give. |
| Feed | Port label, Port binding | See "The feed" below. |
| Power request | Command | One request, one command, one node. |
| Power request result | Outcome | See the outcome map. |
| Scan | (none) | The scan is the provider's. Granite contributes a faster first guess and a second proof. |
| (none) | Intended-off, Boot policy | The controller's own memory. The provider does not see it and must know it exists. |
| (none) | Block switch, as something to configure | Not the provider's. |
| (none) | Plane, Unit, Slot, Latch | Never on the provider's side. A latch reaches the provider only as an outcome or a fault to show. |

## Verb map

| Provider asks | Granite verb | What differs from a power strip |
|---|---|---|
| power on | `on` | Also presses the power button if the host stays dark. Up to about 30 s. |
| power off | `off` | A shutdown of the operating system, not a cut. Takes up to `t_soft_off_s` + 12 s (132 s by default). The rail stays on (standby power) when the host obeys. |
| power cycle | `cycle` | Runs wholly in the controller. No shutdown. |
| cut power | `force_power_off` (now), or `force_off` (button held first, then always cut) | A separate request; never a silent fallback of power off. |
| outlet read | `GET /api/v1/nodes` | |
| reach | `GET /id` | |
| where is this MAC | `GET /api/v1/switch/hosts` | Read only. |

Not sent by the provider: `power_on`, `power_off`, `on_all`,
`clear_latch`, `unit_reset`, `plane_reboot`, `reset`, `press`, any
target other than a single node id, any `switch_*` command, any config
write.

## State map

| Granite `power` | Outlet state | Note |
|---|---|---|
| `on` | on | |
| `starting` | on | |
| `off` | off | |
| `fault` | unknown | Information is lost here: `fault` means latched or held off, which a person must see. Show the node's `faults`. |
| `unknown` | unknown | The plane is not answering. |
| node not present | no such outlet | |

`host` (`on`, `off`, `sleep`, `unknown`) has no place in the provider's
outlet state. After a graceful power off the truthful reading is
"outlet on, machine off".

## Outcome map

| Granite outcome | Power request result | What the provider does |
|---|---|---|
| HTTP 400 at submit (`node N is not present`, ...) | refused | No retry. The outlet does not exist now. |
| `accepted` | (not a result) | Keep the command id and poll. |
| `done` | done | For power off the host is dark. Flags `hard_cut` / `rail_cut` say power was pulled without a shutdown. |
| `failed: conflict` | busy | Wait until the node is not `busy`, then submit once more if still wanted. |
| `failed: no_host_light` after `on` (before 2026-12-27: `failed` with `cross_check` in the node's faults) | done, flagged | The rail is up and the machine may be booting; no power LED was seen. On, not off. |
| `slot latched: <latch>` | failed, needs a person | Report. Do not retry. An operator clears it. |
| `absent`, `link_lost`, `timed_out` | unknown | Read the node's `power` and `host` and take those. |
| 404 on `GET /api/v1/jobs/<id>`, or `uptime_s` went down | unknown | The controller forgot or rebooted. Read the node and take that. |
| 401 / 403 | credentials / not set up | A fault of the power source, not of the request. |

## The feed: three sources of the same fact

"Outlet N feeds machine M" can be known three ways. They are different
in strength and an integration should keep which one it has.

| Source | Strength | Where |
|---|---|---|
| Granite's Port label: the installer wrote that switch port P is node N; machine M's MAC is on port P | assumed | `GET /api/v1/switch/hosts` gives MAC -> node directly |
| Granite's Port binding: the controller saw port P react when it powered node N alone | proven by the controller | `bound_node`, `switch.bindings`, `switch.node_mismatch` in `GET /api/v1/state` |
| The provider's scan: it cycled outlet N and machine M asked to boot | proven by the provider | the provider's own |

A contradiction between any two (a port in `node_mismatch`, or a scan
that finds another machine than the label says) is a cabling or
labelling fault to show to a person, never something to resolve
silently.

A scan that cycles one outlet at a time is also what lets the
controller make its bindings (invariant G15).

## Invariants of the integration

- **B1** The outlet number sent to a controller is the node id, and
  only single node ids are sent.
- **B2** One request at a time per controller (G5), keyed by the
  controller's identity.
- **B3** Submit, keep the command id, poll. Never `?wait=1`.
- **B4** Power off is `off`. The provider never turns a slow or failed
  power off into a cut on its own.
- **B5** Power cycle is one `cycle` request (P9, and the controller
  cannot be left dark by a provider that dies in the middle).
- **B6** A `cycle` whose outcome is unknown is not sent again before
  the node has been read.
- **B7** The provider never writes the block switch and never connects
  to it (G7). It reads the two switch routes.
- **B8** The provider's inventory is the record of which machine is on
  which outlet. The controller's Intended-off and Boot policy are the
  record of what happens after a power loss. A machine cut with
  `force_off` or `force_power_off` stays off across a power loss; one
  shut down with `off` follows its boot policy and BIOS.
- **B9** Cold start of a frame is the controller's (`on_all`, boot
  policies), not a loop of power on.
- **B10** The certificate pin is stored with the power source and a
  mismatch refuses the connection.
- **B11** A latch or a fault is shown, never cleared by the provider.

## Where the driver stands today (bc6eb01 against 79c02c9)

What the code already does as above: the kind `granite` and its client
library; node id as outlet with a 1..64 check
(`metal:crates/my_provider_compute_metal_server/src/pdu.rs:50`); the
token as one secret; a pinned TLS verifier
(`metal:crates/my_granite_pdu_lib/src/pin.rs`); submit and poll with one
retry on `conflict` and the limits of the book
(`metal:crates/my_granite_pdu_lib/src/client.rs:241`); its own lock per
controller; placement from `/switch/hosts`
(`metal:crates/my_provider_compute_metal_server/src/scan.rs:1117`);
`pdu_add` reads the pin and makes the controller's DHCP lease static
(`metal:crates/my_provider_compute_metal_server/src/rpc/provider_impl.rs:1350`).

Gaps between this ontology and the code, each a concrete piece of work:

| Gap | Now | Concept it breaks |
|---|---|---|
| Outcome is read by polling `GET /api/v1/nodes` and matching `last_job` | The controller has `GET /api/v1/jobs/<command id>` since 2026-12-02; `last_job` can be overwritten by another command | Command vs Job; G2 |
| A controller reboot is not detected | `uptime_s` is read once, for display | G6; outcome "unknown" |
| The controller's proof of a feed is not read | Only the label (`/switch/hosts`) is used; `bindings` and `node_mismatch` in `/api/v1/state` are not | The feed's strength |
| `fault` becomes "unknown" | The node's `faults` are not carried to the outlet | Outlet state vs Fault |
| "Cut power" is not a request a caller can make | `force_off` and `force_power_off` exist in the library; `PowerAction` has only On, Off, Cycle | Verb map; B4 |
| "Outlet on, machine off" cannot be said | `host` is not carried | Rail vs Host |
| The minimal server has no `granite` kind | Only the full server | Power source kind |
| Granite is chosen by `is_granite` string checks in the scan | Seven places | P7: capabilities |

## Vocabulary across the two

| Word | In Granite | In the provider | Say |
|---|---|---|---|
| node | a power position, id 1..64 | a computer | "Granite node" / "machine" |
| outlet | (a client's word for a node) | a switched output | outlet = Granite node |
| port | a switch port | outlet number, TCP port, router interface | qualify every time |
| off | shutdown, standby stays | power cut | "power off" / "cut power" |
| power | the rail | the outlet's state | same thing; not the machine |
| hold | (button hold, 5 s) | boot mode "wait"; a broker's claim | never bare |
| job | the plane's sequence | (a scan run) | "command id" for the key |
| PDU | (the provider's word for a controller) | a power source | |
| controller | the Granite device | (also used for the Granite device) | |
| provider | (the client) | the service on the router | |
