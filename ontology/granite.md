# Ontology: a Granite controller, as a client sees it

Stance: describes what is built (master 79c02c9). Conventions are in
[README.md](README.md). The wire details are in the book:
`granite:site/src/integrating/overview.md`,
`granite:site/src/integrating/power-driver.md`,
`granite:site/src/integrating/switch.md`,
`granite:site/src/reference/http-api.md`.

## The model in five sentences

A **Controller** is one network device that powers up to 64 **Nodes**.
A Node is one place where a computer is powered; the client names it by
its **node id** and never by anything below it. The client asks for an
outcome with a **Verb**; the controller turns that into a **Command**,
the plane runs it as a **Job**, and the **Outcome** is read back later.
The controller keeps its own memory (**Intended-off**, **Boot policy**)
and acts on it without the client. The controller owns the **Block
switch**; a client reads it and never writes it.

## Layers

```
client-visible   Controller -- Node (id 1..64) -- Rail, Host
                      |           \-- Command -> Job -> Outcome
                      \-- Block switch -- Switch port -- (label) Node

below the id     Plane (0..7) -- Unit (0..3) -- Slot (0..7) -- Power module
(operators only)

above            Site -- Pod -- Block     (words of the installation, not on the API)
```

A client that is a power driver stays in the top layer. The lower layer
is here so that an agent reading logs, events or operator pages knows
what the words mean, not so that it uses them.

## Concepts: client-visible

### Controller

| | |
|---|---|
| **Is** | The one device of a block that speaks to the network: it serves the API, commands the planes and owns the block switch. |
| **Identity** | Device id, `granite-` plus the last three bytes of its Ethernet MAC in hex (`granite-b4499b`), unless provisioning set `sys.device_id`. Stable for the life of the board. Secondary: its MAC (what a DHCP server sees). Its IP address is not its identity. |
| **Also called** | device; "PDU" by the metal provider |
| **Not** | A plane. A controller holds no power electronics; with the controller off or rebooting, every rail stays as it was. |
| **States** | set up or not (`password_set`); firmware slot state (`ota.state`). Liveness is `GET /id` answering. |
| **Owner** | The installer (setup, config, tokens). A client changes nothing on the controller itself, with one exception: installing its own named token. |
| **Bound to** | `GET /id` (no login, also on port 80); `granite:firmware/granite-fw/src/platform/identity.rs`; `granite:firmware/granite-core/src/api.rs` |

### Node

| | |
|---|---|
| **Is** | One place on a frame where a computer gets its power and its front-panel wiring. It exists whether or not a computer is there. |
| **Identity** | Node id, an integer `1`..`64`, equal to `8 x plane + slot + 1`. Fixed by where the hardware sits (plane address straps, slot position); it cannot be renumbered, and survives reboots and a plane swap with the same straps. Scoped to one controller: the full name of a node is (device id, node id). |
| **Also called** | outlet (by a PDU client); slot (one layer down, different numbering); `node<N>` is only its default display name |
| **Not** | The computer. A node has a Host behind it; the node stays when the machine is replaced. Not a "node" in the provider's sense (there a node is a Machine). |
| **States** | present or not present. A node missing from `GET /api/v1/nodes` is not present (empty slot, or its plane is not answering): an outlet that does not exist right now, not an error. `busy` while a job runs on it. |
| **Owner** | The controller. A client changes a node only through Verbs. |
| **Bound to** | `GET /api/v1/nodes`, `GET /api/v1/state`; `NodeStatePayload` in `granite:firmware/granite-core/src/msg.rs`; `NodeObs` in `granite:firmware/granite-core/src/observed.rs`; numbering in `granite:firmware/granite-core/src/plane/mod.rs` |

### Rail

| | |
|---|---|
| **Is** | The switched 19 V output of a node. "Power on the outlet". |
| **Identity** | The node id; a node has exactly one rail. |
| **Also called** | `power` (the field); outlet state |
| **Not** | The Host. A rail can be on with the machine shut down (standby power), and that is the normal state after a graceful `off`. |
| **States** | `power`: `off`, `on`, `starting`, `fault` (latched, or held off by the plane), `absent`, `unknown` (plane not answering). |
| **Owner** | The plane, on the controller's orders. |
| **Bound to** | `PowerState` in `granite:firmware/granite-core/src/plane/model.rs` |

### Host

| | |
|---|---|
| **Is** | The computer behind a node, as far as the controller can tell from the power LED and the power draw. |
| **Identity** | None of its own on the controller: it is "the host of node N". Its MAC is learned only through the block switch. |
| **Also called** | machine |
| **Not** | The Rail. |
| **States** | `host`: `on`, `off`, `sleep`, `unknown` (rail off, no front panel, or nothing to tell). A hung host is not a state the controller can see. |
| **Owner** | Whoever runs the machine. The controller only presses its buttons. |
| **Bound to** | `HostState` in `granite:firmware/granite-core/src/plane/model.rs` |

### Node settings

| | |
|---|---|
| **Is** | What the installer has told the controller about one node: its name, whether it has a front-panel cable, how `off` escalates, how long to wait for a shutdown, its boot policy. |
| **Identity** | The node id. Kept for a node that is not present. |
| **States** | `front_panel` true/false; `escalation` (default `hold_then_cut`); `t_soft_off_s` (default 120); `boot_policy`. |
| **Owner** | The installer. A power driver reads `t_soft_off_s` and nothing else. |
| **Bound to** | config section `nodes`; `settings` in `GET /api/v1/nodes`; `NodeSettings` in `granite:firmware/granite-core/src/node.rs` |

### Boot policy

| | |
|---|---|
| **Is** | What the controller does with a node when its plane has just started. |
| **Identity** | Part of the Node settings. |
| **States** | `leave` (default), `on`, `off`. |
| **Owner** | The installer. |
| **Bound to** | `BootPolicy` in `granite:firmware/granite-core/src/node.rs`; applied in `granite:firmware/granite-core/src/boot.rs` |

### Intended-off

| | |
|---|---|
| **Is** | The controller's durable memory of the nodes whose rail it was told to cut. |
| **Identity** | A set of node ids, one per controller, kept in flash. |
| **Not** | The client's record of what should be on. It is the controller's own, and it wins after a plane power loss. |
| **States** | A node is in the set or not. Enters: `power_off`, `force_power_off`, an `off` or `force_off` that ended with the rail cut, any off on a node without front panel. Leaves: any verb that wants the rail up, whatever its outcome. A graceful `off` that the host obeyed does not enter. |
| **Owner** | The controller. A client changes it only as a side effect of Verbs. |
| **Bound to** | `granite:firmware/granite-core/src/plane/intent.rs`; `intended_off` on the node in `GET /api/v1/nodes`, `GET /api/v1/state` and the retained MQTT `state` (present only when true); event `intended_off_reapplied`; `code: intent_cleared` when an entry for an absent node is dropped |

### Verb

| | |
|---|---|
| **Is** | The name of an outcome a client may ask for on a node. |
| **Identity** | Its name. The list is closed and is returned in `verbs` of `GET /api/v1/nodes`. |
| **Also called** | `action` (the field name in the command envelope and in events) |
| **Bound to** | `CommandKind::PLANE_VERBS` in `granite:firmware/granite-core/src/msg.rs`; semantics in `granite:site/src/operation/nodes.md`. See the Verbs table below. |

### Command

| | |
|---|---|
| **Is** | One accepted request: a verb, a target, and who is waiting for the answer. |
| **Identity** | Command id, a string the controller makes for an HTTP request: `api-<boot>-<n>` (`api-7f3a91c2-9`), where `<boot>` is the Boot id and `n` counts from 1 within that boot. This is the key a client keeps. An id a client supplies itself (MQTT `cmd`, `POST /api/v1/cmd`) is used as given. |
| **Not** | A Job. A command with target `all` is many jobs; a refusal is a command with no job. |
| **States** | `pending`, `done`. The controller remembers the last 16 finished commands and none across its own reboot; an id from an earlier boot answers 404 and can never match another command. |
| **Owner** | The controller. |
| **Bound to** | `POST /api/v1/nodes/<node>/<verb>` (reply `Reply`), `GET /api/v1/jobs/<command id>`; `JobRecord` in `granite:firmware/granite-core/src/jobs.rs` |

### Job

| | |
|---|---|
| **Is** | One sequence that a plane runs on one node (press, wait, check, cut). |
| **Identity** | Job number, the plane's counter. It restarts when things reboot: never use it as a key. |
| **Not** | A Command. The controller also starts jobs nobody asked for (re-cutting an intended-off node, boot policy, rules); those have ids of their own. |
| **States** | Running, then one Outcome. At most one job per node at a time; a second verb on a busy node ends `failed: conflict` and is not queued. |
| **Owner** | The plane. |
| **Bound to** | `job` in the reply; `last_job` on the node; `granite:firmware/granite-core/src/plane/command.rs`, `granite:firmware/granite-core/src/plane/client.rs`. ADR `granite:firmware/docs/adr/0008-jobs-as-state-machines.md` (proposed, not built) would make its states explicit. |

### Outcome

| | |
|---|---|
| **Is** | How a command ended. |
| **Identity** | Belongs to one command id. |
| **States** | The typed `outcome`, from a closed list: `accepted` (the receipt, not an end), `done`, `refused` (checked and turned down: no job, nothing moved, HTTP 400), `failed`, `absent`, `link_lost`, `timed_out`. Beside it `code` says why (`already`, `hard_cut`, `intent_cleared`, `not_present`, `plane_not_present`, `unit_not_present`, `none_present`, `bad_target`, `no_front_panel`, `bad_argument`, `conflict`, `busy`, `refused`, `failed`, `latched`, `no_host_light`), and `latch` exactly when `code` is `latched`. A command over several nodes carries `total` and `failed_count` and no code. Flags `hard_cut` and `rail_cut` say that power was pulled without a shutdown; they are not states. |
| **Not** | The sentence. `result` and `error` are one text rendered from the typed values, for people; a client acts on `outcome` and `code` and may see the wording change. `ok` is exactly `outcome` being `accepted` or `done`. |
| **Bound to** | `Outcome`, `Code`, `Latch` and the renderer in `granite:firmware/granite-core/src/msg.rs`; `JobOutcome` in `granite:firmware/granite-core/src/plane/command.rs`; ADR `granite:firmware/docs/adr/0009-typed-command-outcome.md`; table in `granite:site/src/integrating/power-driver.md` |

### Fault

| | |
|---|---|
| **Is** | A named condition on a node that a human should see. |
| **Identity** | (node id, fault name). |
| **States** | Names: `absent`, `tripped`, `power_limit`, `retry_limit`, `unit_latched_off`, `cross_check`, `powered_while_off`. Present in `faults` only when set. |
| **Not** | An Outcome. A fault is a standing condition; an outcome is the end of one command. `busy` is not a fault. |
| **Owner** | The plane raises them. An operator clears a latch; a power driver never does. |
| **Bound to** | `NodeFaultsObs` in `granite:firmware/granite-core/src/observed.rs` |

### Latch

| | |
|---|---|
| **Is** | A protective cut of a slot that stays until someone clears it. |
| **Identity** | (node id, latch kind). |
| **Also called** | trip; `ov_latched` before 2026-11-30 |
| **States** | `tripped` (module overvoltage kill, or loss of power-good: a short or overload), `power_limit_tripped`, `unit_latched_off`. Note the spelling: as a Fault and in the typed `latch` field the second reads `power_limit`, while the sentence `slot latched: power_limit_tripped` keeps the plane's bit name. |
| **Owner** | The plane sets it; an operator clears it with `clear_latch` or `unit_reset`. |
| **Bound to** | `SlotLatch` (the text name) in `granite:firmware/granite-core/src/plane/command.rs`; `Latch` (the typed field) in `granite:firmware/granite-core/src/msg.rs` |

### API token

| | |
|---|---|
| **Is** | A named secret that authorises requests to one controller. |
| **Identity** | Its name on that controller. The value is stored hashed and never shown again. |
| **States** | exists or not. Replacing the value takes effect at once. |
| **Owner** | The installer, or a client installing its own value under its own name (`PUT /api/v1/security/tokens/<name>`), the same on every controller of a fleet. |
| **Bound to** | `granite:site/src/integrating/overview.md` ("Connecting"); `granite:firmware/granite-core/src/api.rs` |

### Boot id

| | |
|---|---|
| **Is** | An identifier for one run of the controller: eight lower-case hex digits from its random generator, made at start and kept in RAM. |
| **Identity** | One per boot. Nothing is written to flash, so it is not an identity of the device. |
| **Not** | The Boot reason, and not a counter: it says nothing about how many times the controller has started. |
| **States** | Set for the life of the run; a new one at every start. |
| **Owner** | The controller. |
| **Bound to** | `boot` in `GET /id` and in the retained MQTT `status`; the middle part of every Command id the controller makes; `granite:firmware/granite-core/src/api.rs` (`new_boot_id`). ADR `granite:firmware/docs/adr/0009-typed-command-outcome.md` |

### Certificate pin

| | |
|---|---|
| **Is** | The SHA-256 of the controller's own self-signed certificate, which a client stores to recognise the controller later. |
| **Identity** | One per controller; changes only when the certificate is replaced on purpose, at the next reboot. |
| **Owner** | The controller issues it; the client stores it with the controller's entry. |
| **Bound to** | `cert_sha256` in `GET /id` |

### Block switch

| | |
|---|---|
| **Is** | The Ethernet switch of a block (Sodola SL902), run by that block's controller. |
| **Identity** | `switch` = 1 or 2 on its controller (config sections `switch`, `switch2`). |
| **States** | `reachable`; `managed`; flags `drift`, `mismatch`, `fw_unknown`, `mgmt_exposed`, present only when set. |
| **Owner** | The controller, alone. See invariant G7. |
| **Bound to** | `GET /api/v1/switch/ports`, `GET /api/v1/switch/hosts`, `switch` in `GET /api/v1/state`; `granite:firmware/docs/switch.md`; ADR `granite:firmware/docs/adr/0006-block-switch.md` |

### Switch port

| | |
|---|---|
| **Is** | One port of a block switch. |
| **Identity** | (switch, port), port `1`..`9` (9 is the SFP+). |
| **Not** | A node, an outlet, or a TCP port. |
| **States** | `enabled`, `link`, `speed`, `vlan_mode`, `vlan`; the MACs learned on it. |
| **Owner** | The controller. |
| **Bound to** | `ports[]` of the switch routes |

### Port label and Port binding

| | |
|---|---|
| **Is** | Two answers to "which node is cabled to this switch port": the **label** is what the installer wrote down; the **binding** is what the controller observed (the port whose link moved, or where a MAC appeared, when it powered exactly one node). |
| **Identity** | (switch, port) -> node id. |
| **States** | label only; label proven (`bound_node` equals `node`); contradicted (the port is in `node_mismatch`). |
| **Owner** | The installer writes the label; the controller makes the binding. |
| **Bound to** | `ports[].node` (label) on the two switch routes; `bound_node`, `switch.bindings`, `switch.node_mismatch` in `GET /api/v1/state` only |

## Concepts: below the node id

A power driver does not use these. They appear in logs, events, the
operator pages and the targets `planeN`, `planeN.unitU`.

| Concept | Is | Identity |
|---|---|---|
| **Plane** | The power backplane of up to 8 nodes: one core board plus 1 to 4 units, on the controller's CAN FD link. | Plane number `0`..`7`, set by straps; link address `0x30 + number`. On the wire `plane`, and `address` in decimal. |
| **Unit** | One board of a plane carrying two slots, with its own input hot-swap. | (plane, unit `0`..`3`); carries slots `2U` and `2U+1`. |
| **Slot** | One power position on a plane. A node is a slot seen from outside. | (plane, slot `0`..`7`). Node id = `8 x plane + slot + 1`. |
| **Power module** | The converter screwed onto a slot (PM-19V-250W-B). | The slot it sits on; `module_class` read from its ID resistor. |
| **Rule** | An installer-enabled reaction (leak, over-temperature) that can `force_off` nodes. | Rule id. |
| **Event** | Something that happened, published on MQTT. | `kind`: `node_state`, `accepted`, `action_done`, `action_failed`, `plane`, `switch`, `rule_fired`, `ota`, `config`, `security`, `sys`. |

Bound to: `granite:firmware/granite-proto/src/lib.rs`,
`granite:docs/adr/0005-chained-plane-boards.md`,
`granite:firmware/docs/mqtt.md`.

**Site, pod, block** are installation words: a block is one controller,
one or more planes and one switch; a pod is several blocks; `site` is
only a level in the MQTT topic. None of them is an object on the API.

## Relations

| Source | Edge | Target | Cardinality | Note |
|---|---|---|---|---|
| Controller | has_node | Node | one_to_many | up to 64 |
| Node | has_rail | Rail | one_to_one | |
| Node | powers | Host | one_to_one | zero or one host |
| Node | has_settings | Node settings | one_to_one | |
| Node settings | has_boot_policy | Boot policy | one_to_one | |
| Controller | remembers_off | Node | one_to_many | the Intended-off set |
| Command | uses_verb | Verb | many_to_one | |
| Command | targets | Node | many_to_many | one node for a power driver |
| Command | runs_as | Job | one_to_many | zero for a refusal |
| Job | runs_on | Node | many_to_one | one at a time per node |
| Command | ends_with | Outcome | one_to_one | |
| Node | has_fault | Fault | one_to_many | |
| Node | has_latch | Latch | one_to_many | |
| Controller | accepts | API token | one_to_many | |
| Controller | presents | Certificate pin | one_to_one | |
| Controller | owns | Block switch | one_to_many | one or two |
| Block switch | has_port | Switch port | one_to_many | 9 |
| Switch port | labelled_as | Node | many_to_one | the installer's label |
| Switch port | bound_to | Node | many_to_one | the controller's proof |
| Switch port | sees_mac_of | Host | one_to_many | |
| Controller | has_plane | Plane | one_to_many | up to 8 |
| Plane | has_unit | Unit | one_to_many | 1 to 4 |
| Unit | has_slot | Slot | one_to_many | 2 |
| Slot | is_node | Node | one_to_one | |
| Slot | carries | Power module | one_to_one | |

## Verbs

All are `POST /api/v1/nodes/<target>/<verb>`. "Repeat" says whether
sending it again, not knowing how the first ended, is safe.

Verbs for a power driver:

| Verb | Asks for | Before | Ends with | Repeat |
|---|---|---|---|---|
| `on` | The host running. | any | Rail on; power button pressed once if the host stayed dark. Host already on: nothing happens. Up to about 30 s. | safe |
| `off` | The host shut down. | any | Short button press, wait `t_soft_off_s`, then per the node's `escalation` (default: hold 5 s, then cut). Host dark; rail still on if the host obeyed. Host already dark: nothing happens. Up to `t_soft_off_s` + 12 s. | safe |
| `cycle` | Power removed and restored. | any | Rail off, 5 s, rail on, button if dark. No shutdown. Runs wholly in the controller and plane. | not safe: read the node first |
| `force_off` | Power gone, button first. | any | Hold 5 s, then the rail is always cut. Enters Intended-off. | safe |
| `force_power_off` | Power gone now. | any | Rail cut, no button. `hard_cut`. Enters Intended-off. | safe |

Verbs for operators and rules (a power driver does not send these):
`power_on`, `power_off` (rail only), `force_button_off`, `reset`,
`press`, `on_all` (staggered `on` over every dark present node),
`clear_latch`, `unit_reset` (target `planeN.unitU`), `plane_reboot`
(target `planeN`). Targets `all`, `planeN`, `planeN.unitU` are theirs
too.

On a node with `front_panel: false`: `on` is the rail alone, and `off`
and `cycle` cut the rail with no shutdown (`rail cut, no shutdown`).

Reading is not a verb: `GET /id`, `GET /api/v1/nodes`,
`GET /api/v1/jobs/<command id>`, `GET /api/v1/switch/ports`,
`GET /api/v1/switch/hosts`, `GET /api/v1/state`.

## Invariants

- **G1** The node id is the only address a client uses. Planes, units
  and slots never appear in a client's data.
- **G2** `accepted` is a receipt. The outcome is read from
  `GET /api/v1/jobs/<command id>`, or from the node's `last_job`
  matched on `id`.
- **G2a** A client branches on the typed `outcome` and `code` and shows
  `result` / `error` to people. The text is rendered from those fields
  and may be reworded; the two lists are closed, an unknown code reads
  as "no code", and a code never changes meaning.
- **G3** A command is keyed by its command id, never by the job number.
- **G4** At most one job per node. A second verb fails `conflict`; it
  is never queued.
- **G5** The controller serves HTTP from one task: one request at a
  time, and a client does not use `?wait=1`.
- **G6** A controller reboot moves no rail and presses no button.
  Pending commands are forgotten; the node's `power` and `host` are
  then the outcome. `boot` in `GET /id` changing marks the reboot
  (`uptime_s` going down says the same, less firmly), and an id made
  before it matches nothing after it.
- **G7** The controller alone talks to the block switch. A client never
  writes switch config, never sends a `switch_*` command and never
  connects to the switch's own address.
- **G8** No node port carries VLAN 1 (the switch's management VLAN).
- **G9** A rail the controller was told to cut stays cut across a plane
  power loss, and the boot policy does not run for that node. A
  graceful `off` that the host obeyed is not remembered.
- **G10** A rail-on verb that ends with the slot latched reports
  `slot latched: <latch>`. A client reports it and does not retry.
- **G11** `on` can end `failed: no_host_light` with the rail up and
  `cross_check` set. The node is then on but flagged, not off.
- **G12** `GET /id` needs no login and identifies a Granite controller.
  Every other route needs a token, and answers 403 until the controller
  has been set up.
- **G13** A client pins the certificate from `GET /id` when it adds the
  controller and refuses a different one afterwards.
- **G14** Within `/api/v1` fields are added, never renamed. A client
  ignores unknown fields and selects nodes by `node`, never by position.
- **G15** A switch-port binding is made only when one node is acted on
  at a time.

## Vocabulary traps

| Word | Meanings | Use |
|---|---|---|
| node | Granite: a power position (id 1..64). Metal provider: a computer. | Say "Granite node" or "node id" here; the provider's thing is a Machine. |
| outlet | A PDU client's word for a Granite node. | Same thing as node id. |
| slot | Position 0..7 on one plane. | Not the node id; never on a client's side. |
| port | Switch port; the node's power connector on a module; `port_on` etc. in a PDU driver; a TCP port. | Always qualify: "switch port". |
| power | The field `power` is the Rail, not the Host. | A host can be `off` with `power: on`. |
| off | `off` is a shutdown that leaves standby power on; `power_off` and `force_power_off` cut the rail. | |
| job / command | The plane's sequence / the client's request. | Key on the command id. |
| action / verb | Same thing: field name / doc word. | |
| tripped / ov_latched | Same latch; renamed 2026-11-30. | `tripped`. |
| `power_limit` / `power_limit_tripped` | The fault name, which is also the typed `latch` value / the latch name in an outcome text. | Branch on `latch`. |
| outcome / result | The typed field from a closed list / the sentence for people. | Act on `outcome` and `code`; log `result` or `error`. |
| boot id / boot reason | `boot`, eight hex digits identifying this run / `boot_reason`, why the controller started. | |
| last_job / last_action | Same field; older documents say `last_action`. | `last_job`. |
