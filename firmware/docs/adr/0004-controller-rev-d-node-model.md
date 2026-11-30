# Controller rev D: nodes on planes

**Status**: Accepted (implemented 2026-10-29; see "As built" below)
**Date**: 2026-10-29
**Updated**: 2026-11-30 (naming only: the node fault and plane event
`ov_latched` is `tripped`, and the job error is `slot latched: tripped`;
the latch has three sources - the module's OV_KILL, the slot monitor's
ALERT (the power limit) and the PGOOD-loss trip, which is what a short
on a node port sets - and only one of them is an overvoltage. Wire
values, bits and tags are unchanged)

Related: firmware/docs/adr/0001-firmware-architecture.md (the rev C
controller firmware this builds on), 0002-plane-core-firmware.md,
0003-plane-link-protocol.md, docs/adr/0001-48v-power-plane.md
("Controller rev D"), docs/adr/0005-chained-plane-boards.md.

---

## Context

The rev C controller presses each node's PWR / RST button through its
own photoMOS (U14 MCP23017, 16 relays), reads the power LED (U15), and
runs the press timing itself (actuator.rs, hardware deadline on
GPIO10). A node is "a pair of buttons and an LED", nodes 1-8, fixed.

With the plane, all of that sits on the plane: per slot a hot-swap
rail, the buttons, the LED, V / I / P, energy, temperature, module ID,
latches, and the sequencing (ADR 0002). The controller's own node
section is dead weight, and its model is too small: a node now has a
power rail with telemetry and faults, and a controller serves up to 8
planes of up to 8 slots.

What the controller keeps (ADR 0001 of the plane): ESP32-C6, W5500
Ethernet, USB-C service port, DS18B20 probes, TMP1075, J9 Qwiic port,
dry-contact inputs, status LED, and the network side of the firmware.
In the firmware that is most of granite-core: dispatcher, command
vocabulary, MQTT, HTTP API and auth, config with commit-confirm, rules,
Modbus server, OTA, store, identity, granite-sim, web UI.

Rev C stays in granite_controller with its own firmware for demos.
This repo's firmware targets rev D only.

---

## Decision

1. **Rev C code goes.** In this repo: hw/expanders, relays, sense and
   the press engine of actuator.rs are removed; NodeSwitches,
   NodeSense and DryInputs-on-an-expander leave hal.rs. Everything
   else is kept and extended. No rev C / rev D feature flags.

2. **A node is a slot on a plane.**
   - Node id = 8 x (plane address - 0x30) + slot + 1, so 1-64,
     fixed by the plane's address straps and the slot position. A
     node keeps its id across reboots, re-discovery and a plane swap
     with the same straps.
   - Config gives each node an optional name and per-node settings
     (boot policy, LED sense enabled, soft-off timeout). Nodes that
     are not present are not listed in state payloads; their config
     is kept.
   - Planes and units are objects of their own (plane 0-7, unit 0-3
     per plane) with state and telemetry.

3. **Node state has two axes.**
   - Power (the rail): `off` (OFF set), `on` (PGD), `starting`,
     `fault` (the slot trip latch, power limit trip, retry limit, unit
     hot-swap latched off), `absent` (no module or no unit), `unknown`
     (plane not answering).
   - Host (the motherboard, from the LED): `off`, `on`, `sleep`
     (blinking), `unknown` (rail off, LED sense disabled, or no data).
     Since 2026-11-25 `off` also needs standby-power evidence that a
     node is there at all: see "A dark LED alone is not `off`" below.
   - Plus telemetry: V, I, P, P min / max, temperature, energy, module
     class.

4. **Commands.** The rev C verbs keep their names and meaning, so MQTT
   and API clients keep working; each becomes one plane command (the
   plane runs the sequence, ADR 0002 decision 6):

   | Verb | Meaning | Plane command |
   |---|---|---|
   | on | rail on if needed, then PWR if the host stays dark | node on (new, see below) |
   | off | soft off: short PWR, wait for the host to go dark, then force_off | node off (new), escalate 3 |
   | force_off | hold PWR 5 s; rail cut if the host is still on | node off, timeout 0, escalate 3 |
   | reset | RST press | press RST |
   | cycle | rail off, wait, rail on, PWR if dark | power-cycle (0x47) |
   | press | raw PWR / RST press | press PWR / RST |
   | on_all | staggered `on` over a set of nodes | stagger on (0x4B) + node on |

   New verbs: `power_on` / `power_off` (rail only, no buttons),
   `clear_latch`, `unit_reset` (unit hot-swap), `plane_reboot`.
   `force_off` keeps its rev C meaning (hold PWR 5 s) and adds a rail
   cut when the host LED is still on after the hold, so it always
   ends with the node off (user 2026-10-29). `off` escalates to the
   same after t_soft_off. A node turned off by the hold keeps its
   standby power; only a node that ignored the button loses it. The
   escalation is a per-node setting (none / hold / hold then cut),
   default hold then cut.

   Two plane commands are added to ADR 0003 (still Proposed): 0x50
   node on [u8 slot, u16 LED timeout s] and 0x51 node off [u8 slot,
   u16 timeout s, u8 escalate].

   The per-node settings travel with the verb as a `NodeOptions` (LED
   timeout, soft-off window, escalation), so the dispatcher is the only
   place that reads a node's configuration. `args.no_escalate` of the
   rev C vocabulary maps to escalation `none` and `args.hard` to "do
   not wait for the host LED"; `args.force` is accepted and carried,
   but the plane has the last word on presence.

5. **Plane client** in granite-core (`plane` module), over one new
   HAL trait:

   ```
   trait PlaneLink {
       fn write_read(&mut self, addr: u8, req: &[u8], resp: &mut [u8]) -> Result<usize, LinkError>;
       fn write(&mut self, addr: u8, frame: &[u8]) -> Result<(), LinkError>;
       fn int_asserted(&mut self) -> bool;
   }
   ```

   The client does, per ADR 0003: discovery (scan 0x30-0x37 at boot
   and every 10 s for absent addresses, INFO on find), the poll
   schedule (STATUS + SUMMARY 1 Hz, SLOT / UNIT every 10 s or on
   change), EXP_INT handling (STATUS of every plane, EVENTS where
   pending, EV_ACK), command seq and retries (at most 4 in flight per
   plane), config push (compare the config hash, write on mismatch),
   plane firmware updates (decision 8). It owns the plane models and
   turns plane events into controller events. It is synchronous and
   host-testable like the rest of granite-core.

6. **Commands complete asynchronously.** dispatch() checks the target
   and queues a plane job; the reply says "accepted". The MQTT ack and
   the HTTP job result are published when the plane reports the
   result (ADR 0003 decision 4), as rev C already does for presses.
   Commands to an absent node or plane fail at once.

7. **Network surfaces.**
   - MQTT: same topics. `state` carries `planes[]` (address, type,
     firmware, bus V, units[] with input V / I / P and hot-swap
     state) and `nodes[]` (id, name, plane, slot, power, host,
     telemetry). Published every 10 s and on change; telemetry
     values rounded so "on change" does not fire on noise. New event
     kinds for the plane events.
   - Modbus: map version 2 (map version register stays at its
     address): a fixed register block per node id 1-64 (power, host,
     V, I, P, temperature, energy as 2 x u32, faults), per plane a
     block, command words per node. Absent nodes read 0 with an
     absent bit. modbus_map.rs stays the single source; the docs page
     is generated from it.
   - HTTP API: same routes; `nodes/{target}/{action}` takes the new
     verbs; new read routes for planes and units. Web UI: nodes
     grouped by plane and unit.
   - Rules: new sources node power / host state, node V / I / P /
     temperature, plane bus V, unit input I / P; new actions are the
     new verbs. Evaluation stays at 1 s on the Observed snapshot.

8. **Plane firmware updates come from the controller.**
   - The controller's signed OTA bundle carries the plane image
     (signed with the same fleet key, ADR 0002 decision 9); an API
     upload of a plane image alone is also accepted.
   - Policy (config): `manual` (default) or `auto` (after the
     controller itself is confirmed, update every plane whose version
     differs, one at a time, never while a node sequence runs on it).
   - The controller confirms a plane image after reading INFO and
     seeing the units it saw before.

9. **Hardware the firmware assumes** (rev D board, own spec to follow):
   - Plane link on the HP I2C peripheral (hardware master, repeated
     start, clock stretch timeout set) at 100 kHz, 4.7k pull-ups and
     3V3 on the controller side, 5-pin JST PH to the planes' J2
     (3V3, GND, SCL, SDA, INT), EXP_INT on GPIO0.
   - TMP1075 and J9 Qwiic on the LP I2C pins.
   - Four dry-contact inputs straight on MCU GPIOs (U15 is gone),
     non-strapping pins.
   - 12 V in from up to two planes (J4 CTRL_12V), ideal-diode OR into
     the existing buck; VIN sense rescaled to 12 V.
   - Dropped: the 8 node connectors, 16 photoMOS, U14 / U15, the 19 V
     input and its divider. J8 stays only if an add-on need is named.

---

## Architecture Overview

### Component Breakdown

1. **granite-core** (`firmware/granite-core`)
   - `plane`: client, models (Plane, Unit, Node), discovery, poll
     schedule, command jobs, events, config push, update orchestration.
     Uses granite-proto.
   - `msg`, `dispatch`, `rules`, `observed`, `modbus_map`, `api`,
     `config`: extended for the node model above.
   - `hal`: PlaneLink added; NodeSwitches, NodeSense out.
2. **granite-fw** (`firmware/granite-fw`, ESP32-C6)
   - `hw`: PlaneLink on HP I2C + GPIO0, dry inputs on GPIO, probes,
     TMP1075, VIN, LEDs. platform/ unchanged except the OTA bundle
     carrying the plane image.
3. **granite-sim** (`firmware/granite-sim`)
   - PlaneLink over simulated planes running plane-logic (ADR 0002),
     scenario TOML: planes, units, modules, loads, faults.
4. **web UI** (`firmware/web`): plane / unit / node views.

### Data Flow / Interaction

```
 MQTT / HTTP / Modbus                 rules (1 s)
        \         |        /             |
         v        v       v              v
            dispatch(Command) ----> plane jobs (seq, retry)
                  |                        |
              Observed  <---- plane client: models, poll, events
                  ^                        |
                  |                 PlaneLink (HP I2C, EXP_INT)
               probes, TMP1075,            |
               dry inputs, VIN       planes 0x30-0x37
```

---

## Alternatives Considered

### Keep rev C's node model, add planes beside it
- **The idea**: nodes stay "buttons + LED" 1-8; the plane is a power
  board object with its own channels.
- **Optimizes for**: no change for existing clients.
- **Sharpest tradeoff**: a node's rail and its buttons are on the same
  slot but in two objects; every rule and dashboard joins them by
  hand, and 8 nodes per controller stays the limit.
- **Bets on**: one plane per controller. The user decided several.

### Node ids from config only
- **The idea**: the operator maps (plane, slot) to node ids freely.
- **Optimizes for**: matching an existing numbering in the frame.
- **Sharpest tradeoff**: a wrong or stale map controls the wrong node;
  a fresh controller has no names until configured.
- **Bets on**: careful operators. Names cover the human side; the
  id stays derived from the hardware.

### Controller keeps the sequencing (plane as thin I/O)
- Rejected by the user (ADR 0002 context).

---

## Consequences

### Positive
- A node shows its real power state, telemetry and faults; force_off
  ends with the node off even when the board ignores its button.
- Up to 64 nodes per controller with no code change.
- Clients written for rev C verbs keep working.

### Negative
- MQTT state and Modbus change shape: map version 2, HA templates to
  update.
- force_off can take ~5 s longer than a plain cut when the board
  ignores the hold.
- The controller can no longer act on a node without a working plane.

### Risks
- **ESP32-C6 RAM with 64 nodes**: node models, Observed and the state
  payload grow ~8x. Estimate before building: ~200 bytes per node
  model, ~15 KB; the JSON state payload ~20 KB at 64 nodes, built
  streaming, not in one buffer.
- **I2C master behaviour of ESP-IDF with clock stretching through
  the ISO1640**: bench test in the plane-link spike (ADR 0002).

---

## What an Expert Would Ask

**Q: The controller reboots. Does any node change state?**
A: No. The planes hold their state and sequences on their own. The
controller rediscovers the planes, reads their state, and applies
boot policy only to nodes whose policy says so and only on a plane
boot (boot count changed), never on its own boot.

**Q: A plane reboots (watchdog) while the controller watches. What
then?**
A: Its boot count changes; the controller re-reads INFO, re-pushes
config if the hash differs, raises an event, and shows the nodes the
plane reports. A watchdog reset changes nothing: the plane restores
OFF slots from its backup registers (ADR 0002 decision 3). After a
plane power loss the plane flags "intended state lost"; the controller
then re-applies OFF to every node it last commanded OFF (kept in NVS,
so this also works after both rebooted).

The re-apply is driven by the slot, not by the boot count: a core power
loss takes the boot counter with it (the plane comes back at 1) and the
flag stays up until a reset that keeps VDD, so neither the count nor the
flag's edge can say whether a loss has been answered. While the flag is
up, every node the controller last commanded rail-off whose slot reports
itself enabled again is commanded off, at most once per slot report and
never on a report that crosses the end of a job on that node ("The
re-apply does not answer its own cut", 2026-11-29).
That is self-limiting, and a verb that wants the rail up takes the node
out of the set, so an operator who powers a node on is never fought
over. The boot policies of decision 2 are not such a verb: they skip
every node in the set ("Boot policy and the intended-OFF set",
2026-11-29).

**Q: Two planes in one frame, and the frame numbers its nodes 1-16
left to right. Plane 0 is the right-hand one.**
A: Ids follow the straps, so strap the planes in frame order. Names
carry the labels a site uses. Free remapping was rejected above.

**Q: An MQTT client sends `on` to a node whose unit hot-swap is
latched off.**
A: The plane refuses (not present / fault result), the ack says so
with the reason. `on` does not reset a unit latch; that is
`unit_reset`, a deliberate act. Since 2026-10-30 the latch is the
plane's own (ADR 0002 decision 7a: the unit stage is an auto-retry
LM5069-2), which changes nothing here - the unit is still held off
until someone sends `unit_reset`.

---

## Implementation Plan

### Decisions you will probably want to tweak
- **Node id from straps and slot (1-64).** Alternative: config map.
  Cost to change later: every client and the Modbus map.
- **force_off = 5 s hold, then a rail cut if the LED stays on**, and
  `off` escalates to it. Decided (user 2026-10-29). Alternatives: a
  plain rail cut, or the hold alone. Cost to change: the escalate
  value.
- **Plane updates manual by default.** Alternative: auto. Cost: a
  config default.

### Known unknowns and how the plan absorbs them
- RAM at 64 nodes: default full models; pivot to SUMMARY-only models
  for nodes not looked at if the heap gets tight.
- Modbus clients in the field on map version 1: none known (rev C
  only at the bench); default break, bump the version.

### The mechanical work
- granite-core: plane module, msg / Observed / rules / modbus_map /
  api extended, rev C paths removed; host tests against golden frames
  and the simulated plane.
- granite-sim: fake planes on plane-logic.
- granite-fw: rev D hw layer once the board exists; until then the
  bench runs on rev C hardware with a plane on the J8 pins (GPIO6 / 7,
  software I2C) as a stopgap.
- web UI and docs (home-assistant.md, modbus_map.md) to the new model.

Review asks (answered 2026-10-29 except 2):
1. Node id derived from plane straps and slot (1-64), names in config:
   yes.
2. `force_off`: 5 s hold, then a rail cut if the host is still on;
   `off` escalates to the same: decided.
3. Plane firmware updates manual by default, auto as an option: yes.
4. Rev D hardware: plane link on the HP I2C, dry inputs on GPIOs, two
   12 V inputs OR-ed: yes, into the rev D hardware spec.

---

## Open Questions

**Architecture-changers**
- [x] Review asks 1 and 4 (user 2026-10-29).
- [x] Review ask 2: force_off = hold then cut, off escalates to it
  (user 2026-10-29).

**Behavior definers**
- [x] OFF slots go back OFF after any reset or glitch (user
  2026-10-29): the plane from its backup registers / RAM, the
  controller after a plane power loss ("intended state lost").
- [x] Review ask 3 (user 2026-10-29).
- [ ] HA: MQTT discovery now that the node set is dynamic, or
  templates as today.

---

## As built (2026-10-29)

Implemented in granite-core, granite-sim and granite-fw. The decisions
above are what was built; this section is the detail they left open and
the few places the implementation chose for them. Everything here is a
local choice, reversible without touching the wire format (granite-proto
is untouched).

### Where things live
- **Config.** The per-node settings are a list keyed by node id in the
  existing `nodes` section, not an array of 64: a node that is not
  present keeps its entry (decision 2) and a config with no entries is
  the default for every node. The plane update policy of decision 8 is
  `nodes.plane_update` (`manual` / `auto`); no new section was added.
  `nodes.vin_min_mv` / `vin_max_mv` default to 10 V / 14 V, because rev D
  is fed 12 V from the planes (decision 9).
- **Targets.** `Target` gained `plane` and `unit`, spelled `planeN` and
  `planeN.unitU` on the wire and in a URL; a node id is still a bare
  number and `all` is still `all`.
- **Acks.** `Reply` gained `job`, the plane job id, and the `accepted`
  event carries it too. `granite_core::jobs` holds the pending jobs, so
  the MQTT ack, the HTTP `?wait=1` result and the per-node "last job" in
  the state payload all come from one place in both the firmware and the
  simulator.
- **Events.** The plane's own events and the client's findings are one
  new event kind, `"kind": "plane"`, keyed by `what` (`plane_found`,
  `slot_on`, `tripped`, `intended_off_reapplied`, ...). `node_state`
  carries `power` and `host` instead of rev C's `state` and `led`;
  `soft_off_timeout` is gone, because the plane runs the wait and reports
  the sequence itself.
- **Telemetry rounding.** The state payload carries 0.1 V, 0.1 A, whole
  watts, whole degrees and whole watt-hours. Energy had to be rounded to
  something coarse (Wh) or an on-change publisher would fire every second
  on a node that draws power.

### Modbus map version 2
Sparse, and everything outside it answers exception 2 - the rev C node
registers included, so a version 1 client fails loudly instead of
reading a plausible wrong node. The dry inputs, the link and MQTT bits
and the whole first input-register block (probes, board temperature,
VIN, uptime, firmware, faults, **map version at 14**) keep their
addresses.

| table | block |
|---|---|
| discrete inputs | `100 + id - 1` node rail, `200 + id - 1` node host |
| input registers | `100 + 12 x (id - 1)` node block, `900 + 16 x plane` plane block, `15` planes present, `16` nodes present |
| holding registers | `8` on_all, `9` last result, `100 + id - 1` node command word, `200 + plane` plane command word |
| coils | `100 + id - 1` node rail, read and write |

An absent node reads 0 everywhere with bit 0 of its faults word set.
`module_id_raw` and `id_fault` (2026-11-29) are on MQTT and HTTP only:
the node block's twelve registers are all taken, a thirteenth would move
every node's base address, and neither figure is something a PLC acts
on - the ID verdict already shows as a rail that will not come up.
The per-plane command word (`plane_reboot`, `unit_reset` of unit 0-3) is an
addition: decision 7 names only per-node words, and Modbus was otherwise
the one surface that could not reach a unit latch. `last_result` reports
`absent` where rev C reported `shutdown_pending`, and the fault bitmap's
first two bits are now "a plane stopped answering" and "a node is in
fault" (bit 7 is "no plane at all") where rev C had "expander" and
"sense". `RegisterImage` borrows the snapshot and answers one address at
a time rather than rendering a thousand registers onto a connection
thread's stack.

### HTTP
Same routes, plus `GET /api/v1/planes`, `/api/v1/planes/{n}` and
`/api/v1/planes/{n}/units`. `POST /api/v1/nodes/{target}/{action}` takes
the twelve plane verbs and nothing else, with the new target spellings.

### Boot policy
`on` and `off` are the verbs of decision 4, so a boot policy of `off` on
a node whose host is already dark leaves the rail up: `off` means "shut
the host down", and `power_off` is the verb that means the rail. The
policies run three seconds after a **plane** boot (see the fixes below;
the first implementation ran them three seconds after the dispatcher
started, which is not what this ADR asks for), and they skip the nodes
in the intended-OFF set ("Boot policy and the intended-OFF set",
2026-11-29).

### granite-fw: two marked placeholders
Rev D hardware does not exist, so the board firmware compiles against
the new core with:
- `hw::plane_link::StubPlaneLink`: every address answers NAK, which is
  how the client reads absence. No I2C transaction is performed. The real
  driver (HP I2C, 100 kHz, EXP_INT on GPIO0) comes with the board, and
  the ISO1640 clock-stretch question is the bench test this ADR already
  lists as a risk.
- `hw::dry::DryGpio::unwired`: decision 9 says four dry inputs on
  non-strapping GPIOs but leaves the numbers to the hardware spec, so the
  reads answer "not present" (the snapshot says "never read") until
  `DryGpio::wired` gets a pin map.

Also deferred to the board: the TMP1075 stays on the HP I2C bus, where
rev C has it, rather than moving to the LP pins as decision 9 says. The
OTA probation ladder lost its "expanders initialised" step and did not
gain a plane step: a controller whose planes are unplugged still has to
be able to take a firmware update.

### Fixes after the first pass (2026-10-30)
Six places where the implementation did not do what this ADR says. No
decision changed and `granite-proto` is still untouched.

1. **Target `all`.** Only `on_all` accepted it, so the shipped rules 1
   and 2 (`force_off` on `all`) switched nothing off. Every node verb
   takes `all` now and becomes one plane job per present node, each with
   that node's settings; `granite_core::jobs` keeps one entry per
   command, so the group is acked once with the worst outcome of its
   jobs.
2. **`on_all`.** It named every present slot to the plane's stagger
   (0x4B), which switches a slot off before releasing it, so a running
   node lost its rail. Decision 4 calls the verb a staggered `on`: the
   set is now the present nodes whose host is dark, and only those whose
   rail is down are named to 0x4B. 0x4B itself is unchanged - which
   slots may be cut is the caller's decision (ADR 0002 decision 6).
3. **Default rule 3** tripped below 15 V, the figure for rev C's 19 V
   supply, which a 12 V rev D controller is always below. It watches
   `config::DEFAULT_VIN_MIN_MV` (10 V), the same constant
   `nodes.vin_min_mv` defaults to.
4. **Modbus fault bit 0** (`PLANE_LOST`) was never set. The client
   tracks the addresses it had found and lost, the snapshot carries them
   (`Observed::planes_lost`) and `modbus_map::plane_faults` decides bits
   0, 1 and 7 in one host-tested place.
5. **Acks.** The MQTT completion ack had no `job`; it (and the HTTP
   `?wait=1` outcome) carries the job id of the acceptance now. The ack
   and job deadlines are derived from the command and the node's
   settings (`dispatch::ack_timeout_ms`, `plane::job_timeout_ms`)
   instead of fixed 300 s / 600 s constants, which cut off any node
   whose `t_soft_off_s` was more than a few minutes.
6. **Boot policy** ran once per controller start. It runs per plane boot
   now (`granite_core::boot`): the boot count moved, or the plane came
   up reporting a lost intended state with an uptime under a minute -
   the site power loss that took the controller with it. A controller
   restart on its own commands nothing, which is what this ADR's expert
   answer asks for. Since 2026-11-29 the policies also skip the nodes
   in the intended-OFF set ("Boot policy and the intended-OFF set").

### The unit latch moved into the plane firmware (2026-10-30)
The unit hot-swap is an LM5069-2 now and the latch-off is the plane's
(ADR 0005 decision 3, ADR 0002 decision 7a). Nothing on the controller
side changed: the same `unit_reset` verb, the same `UnitHotSwapReset`
CTRL record, the same `latched_off` flag and
`unit_hot_swap_latched_off` event, and `granite-proto` is untouched.
Two behaviours an operator sees are different:
- `unit_reset` no longer pulses U_OFF for 100 ms. It releases the
  plane's hold, so a unit that is *not* latched keeps both its nodes
  running through the command instead of losing the rail for a tenth of
  a second.
- Its result arrives about a second later and says what came of it:
  `done` when the unit carries power again, `failed` when the fault is
  still there and the plane latched it again. The default job timeout
  covers that easily.

### A dark LED alone is not `off` (2026-11-25)
Decision 3 reads the host axis off the power LED, and the bench showed
what that misses: the TLP291 on the unit board reads an unconnected
front-panel cable exactly like a dark LED. Four slots with -B modules
and no node attached all reported `host: off`, which is a claim about a
motherboard that is not there.

The host axis keeps its four values and the LED keeps deciding `on` and
`sleep` - a lit or blinking LED is proof of a node. What changed is the
dark case, in `plane::model::Node::derive`: with the rail on and the
LED dark the host is `off` only with evidence that a node is behind the
slot, and `unknown` without it. Two kinds of evidence, both cheap:

1. **Standby power.** The slot's INA238 sits on the module's 48 V
   input, where a module with nothing behind it idles at about 2 W. The
   new `nodes.host_detect_w` setting (default 3.0 W, range 0..50,
   whole-section and not per node) is the threshold; `0` restores the
   old LED-only behaviour.
2. **The LED was lit.** `Node::host_seen` is set while the LED is lit or
   blinking and cleared when the rail leaves `on`. A host that shut
   itself down to a standby draw near the threshold is still `off`,
   which is what a numeric hysteresis band would have bought, for one
   bool and no second setting.

The threshold is the one `nodes` setting the plane client has to be
told about (`PlaneClient::set_host_detect_dw`, pushed by
`apply_config`), because the host axis is derived on the poll path and
not when a command is dispatched.

No verb changed. `on_all` already skipped only the hosts that are `on`
or `sleep`, so a slot that moved from `off` to `unknown` is still in
its set, and the plane - not the controller - decides from its own LED
read whether to press PWR. What an operator sees differently: a
`node_host` rule source reads 0 (`unknown`) instead of 1 (`off`) for an
empty slot, the same for Modbus input register `host`, and the MQTT
`host` field says `unknown`. The `host on` discrete input and the
`node_on` rule source are untouched.

### Nodes without a front panel (2026-11-25)
Decided by the user and implemented 2026-11-25, as described here.
`granite-proto`, plane-logic and plane-fd are untouched; the two places
the implementation had to choose for itself are at the end of this
section.

Some nodes have no front-panel cable at all: no PWR, no RST, no LED.
Their BIOS is set to power on after AC loss, so the host starts when the
rail comes up and stops when it goes down. The verbs of decision 4 do
not fit them, and `led_sense = false` does not either:

- `on` still runs the plane's node-on sequence. With no LED it waits the
  settle time, presses PWR, waits again and ends Failed with
  `NO_LED_AFTER_CYCLE` (the `cross_check` fault). On a host that has a
  front panel but powers on from the BIOS, that press shuts it down
  again.
- `off` and `force_off` press and hold a button that reaches nothing,
  then the plane's `ConfirmDark` sees no light and finishes Ok: the
  result says off while the rail stays up and the host keeps running.
  Only escalation `cut` really ends it. (With a front panel and
  `led_sense = false` that Ok is right: the hold did shut the host
  down, the LED just cannot confirm it.)

**Setting.** `front_panel: bool` in `NodeSettings`, default `true`. Per
node, like `led_sense`; with `false` the node's `led_sense` is ignored.
The plane is told nothing: everything below is the controller choosing
other plane commands, so plane-logic and ADR 0003 do not change.

**Verbs on a node with `front_panel = false`:**

| Verb | Becomes | Result |
|---|---|---|
| on | `power_on` (rail only) | Ok on PGD; nothing waits for a host |
| off | `power_off` (rail cut) | Ok when the rail is down, reported as a hard cut |
| force_off | `power_off` | the same |
| cycle | `power_off`, the cycle off delay (`CYCLE_OFF_S`, as for a plane power-cycle), `power_on`, as one controller job | Ok on PGD; a hard cut |
| on_all | the stagger, with `power_on` for these nodes | per node as `on` |
| reset, press | refused at dispatch | `failed`, "no front panel" |
| power_on, power_off, clear_latch, unit_reset | unchanged | unchanged |

**Hard cut.** `off`, `force_off` and `cycle` on such a node cut the
host's power without a shutdown, and every result says so: the ack and
the HTTP job result carry `"hard_cut": true` and the text
`rail cut, no shutdown (no front panel)`, and the `action_done` event
carries the same flag. The web UI labels the button "Power off (hard
cut)". Rules and Modbus command words run the same mapping; they have no
place for the text, so the flag in the event is what records it.

**Boot policy.** Unchanged in meaning, but `on` and `off` now mean the
rail for these nodes: `boot_policy = on` with `front_panel = false` is
"this node powers up at every plane boot", and `off` cuts the rail
(the "Boot policy" note above, where `off` leaves a dark host's rail
up, applies to nodes with a front panel only).

**State.** The power axis is unchanged. The host axis is `unknown`
whenever the rail is down and also with it up: there is no LED, and
standby power cannot tell a running host from one that is booting. The
LED cross-checks (`LED_AT_ZERO_CURRENT`, `LED_WHILE_OFF`,
`NO_LED_AFTER_CYCLE`) are dropped from the node's `faults`, MQTT,
Modbus fault bits and rule sources, so a leftover bit from before the
setting changed does not show either. `front_panel` is published with
the node in `state.nodes[]` and readable over Modbus, so an operator can
see why the node behaves this way.

**Tests.** granite-sim: with `front_panel = false`, `on` ends Ok with no
PWR press seen by the fake host and no `NO_LED_AFTER_CYCLE`; `off` ends
with the rail down and `hard_cut`; `cycle` takes the rail down and up
without a press; `reset` is refused; `boot_policy = on` brings the rail
up after a plane boot; and a node with a front panel behaves exactly as
before.

**As built.** The mapping lives where the verb is built, so the plane
sees nothing of it: the flag travels with the verb in
`plane::NodeOptions` (as `led_sense` and the timings do), and
`NodeCommand::stages` answers with `0x40 enable` instead of 0x50 / 0x51.
`cycle` is the one verb the plane cannot do without a press, so the
client runs it as two stages with `Command::stage_delay_ms` between
them - the only delay the job machinery has. The poll path needs the
flag too (the host axis and the cross-checks), and it gets it the way
`host_detect_w` does: `PlaneClient::set_no_front_panel` takes a bitmap
of node ids, pushed by `apply_config`. The cross-checks are masked in
`observed::NodeObs::of_node`, the one place faults are read from, so
MQTT, Modbus and the rules all drop them together. Two choices this
section left open:
- **Modbus.** `front_panel` is discrete input `300 + id - 1` (1 = the
  panel is cabled), an addition beside the rail and host bits. Nothing
  in the map moved, so a version 2 client reads what it always did.
  `docs/modbus_map.md` is generated and was already stale; it is still
  stale.
- **A button verb on `all`.** `reset` or `press` on `all` is refused for
  a node with no front panel but still runs on the nodes that have one;
  the command fails as a whole only when none of them has.

### Plane log readout (2026-11-25)
Decided by the user and implemented 2026-11-25, as described here.
`granite-proto` and the plane firmware are untouched: the plane already
keeps the ring (ADR 0002 decision 11) and already serves it as LOG 0x08
(ADR 0003), and nothing on the controller read it. On the bench a unit's
hot-swap latched off and nobody could see what the plane saw.

**The component.** `granite_core::plane::log`, owned by the plane
client. Per plane it holds the last read of the ring, a rate limit and
the last read the next one is compared against. Nothing else in the
controller decodes a LOG block.

**When a read happens.** Never on a schedule of its own: the ring is
only interesting after something went wrong, and a poll budget that
pays for it every second would displace the 1 Hz STATUS and SUMMARY.
A read is *armed*, and an armed read happens on the next poll that has
budget left:

- by a plane event that says something did not work, taken from the
  EVENTS block the client already reads: `tripped`,
  `unit_hot_swap_latched_off`, `retry_limit_reached`,
  `power_limit_trip`, `sequence_failed`, `pgd_lost`, `plane_boot`,
  `rolled_back`;
- by a plane reboot, which the client learns from INFO (the ring and the
  plane's clock have started over, and what it wrote on the way up says
  why);
- on demand, through `PlaneClient::request_plane_log`.

One read per plane per 3 s (`log::READ_PERIOD_MS`), counted whether the
transaction succeeded or not, so a plane faulting on every 50 ms cycle -
or one falling off the link - costs one extra transaction every few
seconds and no more.

**What is reported.** Every read returns the whole ring, so the lines
come back again and again. The new read is compared against the kept one
line by line (uptime, level and text), with copies counted: what the new
read holds beyond the kept one is reported, each line once. A plane that
rebooted has a new ring on a new clock, so none of its lines match the
kept ones and all of them are reported; the boot count plays no part,
deliberately. (A high-water mark on the newest uptime was tried first
and was wrong: the new boot count arrives with the next INFO, one poll
after the first read of the new ring, and clearing the mark on it
reported that ring a second time. The ring diff has no such edge.)

**Where a line goes.** Out of the client as
`ClientEvent::PlaneLog { address, level, text, uptime_ms }`. It is a log
line and not an event: `msg::event_from_client` drops it, and
granite-fw puts it in the controller's log ring under the target
`planeN` with the plane's level mapped onto the controller's (1 error,
2 warn, 3 info, anything else debug). The log ring is what publishes it
on `.../log`, so `sys.log_level` filters these lines like any other and
nothing in the plane path knows about MQTT. The plane's own clock
travels in the message text as `[plane <ms> ms]`, because the record's
`ts` is when the controller read the line. The simulator logs the same
lines the same way.

**Reading it back.** `plane_log` with target `planeN` over MQTT, HTTP
and the dispatcher: it answers with the lines the client holds
(`data`: `{"plane", "lines": [{"uptime_ms", "level", "text"}]}`) and
arms a fresh read, whose new lines arrive on `.../log`. (Amended the
same day: the reply carries a read taken for the command and a
`"stale"` flag - see "`plane_log` answers from the fresh read" below.)
`GET /api/v1/planes/<n>/log` is the same command behind the planes
routes of decision 7, and answers `{"ok", "plane", "lines"}`; a plane
that does not answer is a 404. `docs/mqtt.md` section 6.8 is the
operator's side of this.

**Tests.** granite-core: the block decode, the level mapping, the
`planeN` target naming and the ring diff (a second read of the same ring
reports nothing, a line that scrolled out is not reported again, two
identical lines in one ring are both reported once, a ring that started
over is reported whole), the rate limit, and the command's target
checks. granite-sim: a latched unit hot-swap on a simulated plane puts
the plane's own `unit fault, hot-swap held off 1` through as a
`PlaneLog` at level 1 and reports it once across two reads; a latched OV
does the same; a plane that reboots has the boot line of its new ring
reported once; a healthy plane is never asked for its log, and ten
requests inside the rate-limit window cost one read.

**Choices this section left open and the implementation made.**
- The lines are not in `Observed` and so not in `state`: they are a
  diagnostic, read through a command, and a retained `state` payload
  carrying eight lines per plane would publish on every fault line.
- `plane_log` is a read, so it produces no `SideEffect` and the HTTP
  route is a `GET`; it needs the same authentication every other API
  route does.

### `force_off` always ends with the rail down (2026-11-25)
Decided by the user and implemented 2026-11-25, as described here.
`granite-proto`, plane-logic and plane-fd are untouched; the choices
this section left open are at the end of it.

Decision 4 promises that `force_off` "always ends with the node off",
but the plane cuts the rail only when the host LED is still lit after
the 5 s hold (`Phase::ConfirmDark`, escalate 3). A front-panel cable
that is missing or has come loose reads exactly like a dark LED, so on
such a node `force_off` reports done while the rail stays up and the
host keeps running. Seen on the bench (nodes 58-60, 2026-11-25), and
`force_off` on `all` is the documented action of the leak and
over-temperature rules. `front_panel = false` covers the nodes an
operator marked, not a cable that falls out of a normal node.

**`force_off`.** After the plane's node-off sequence (hold PWR, confirm)
has finished, whatever its result, the controller cuts the rail
(`Ctrl::Enable { on: false }`) if the slot still reports it enabled. It
is a second stage of the same job, as `cycle` is for a node without a
front panel, so the plane does not change. A host that the hold did
shut down loses its standby power too (BMC, wake-on-LAN): that is the
price of an emergency verb that cannot be fooled by the cabling. The
job result says which way it ended: `"rail_cut": true` when the
controller had to cut, in the ack, the HTTP job result and the
`action_done` event. Safety rules (`rules.rs`, `force` set) use the
same verb and get the same behaviour.

**`off`.** Stays the graceful verb: a host that shut down keeps its
standby power. When the plane's sequence ends Ok with the rail up and
the LED dark, the controller looks at the slot's power: if it stays
above `nodes.host_running_w` for `HOST_RUNNING_CONFIRM_MS` (2 s, read
from the SUMMARY telemetry it already polls), the host is taken to be
still running behind a front panel the plane cannot see, and the rail
is cut, reported as above with `"rail_cut": true`. Below the threshold
the LED is trusted and the rail stays up. This applies only when the
node's escalation is `hold_then_cut` (the default): an operator who set
`none` or `hold` asked for no cut.

**Setting.** `nodes.host_running_w`, whole-section like
`host_detect_w`, default 15.0 W, range 0..250, `0` turns the `off`
check off. It has to sit above a host's standby draw plus the module's
own idle loss (about 2 W for PM-19V-250W-B) and below the lightest
running host; `host_detect_w` (3 W, "is anything behind the slot") is
far too low for this, because a host in standby with a BMC draws 5-15
W.

**Two explicit verbs** (user, 2026-11-25), additive: `force_off` keeps
the meaning above and stays the verb of the safety rules.

| Verb | Meaning | Plane command |
|---|---|---|
| force_button_off | hold PWR 5 s and nothing else: no rail cut, whatever the LED says | node off, timeout 0, escalate 1 (hold) |
| force_power_off | cut the rail now, no button: the same as `power_off`, reported as a hard cut | 0x40 enable off |

- `force_button_off` on a node with `front_panel = false` is refused at
  dispatch ("no front panel"), like `reset` and `press`, and a UI does
  not show it for such a node (the flag is in `state.nodes[]`). On
  `all` it runs on the nodes that have a panel.
- `force_power_off` carries `"hard_cut": true` and
  `HARD_CUT_TEXT` like the other cuts with no shutdown; `power_off`
  stays the plain rail verb without that wording.
- Both are rule actions and Modbus command words (the next free words
  after the existing ones; map version unchanged).

Whether a front-panel cable is plugged in cannot be detected: an open
cable reads like a dark LED. Only the configured `front_panel` flag is
known, which is why `force_off` itself must not depend on the LED.

**Nodes without a front panel** are unchanged: their `off` and
`force_off` are already the rail cut.

**Tests.** granite-sim: `force_off` on a node whose fake host never
lights (no press felt) ends with the rail down and `rail_cut`;
`force_off` on a host that the hold shuts down also ends with the rail
down; `off` on a dark node drawing more than `host_running_w` ends with
the rail down; `off` on a host that shut down to a standby draw below
it keeps the rail up; `off` with escalation `hold` never cuts; a leak
rule with `force_off` on `all` takes every rail down.

**As built.** The cut is a second stage of the same job, as `cycle` is
for a node without a front panel, so the plane does not change. The
stage machinery needed one addition: a `plane::StageCondition` the
client checks before a stage goes out, because whether a rail has to be
cut is a question about the slot and only the client reads SUMMARY.
Two conditions, one per verb - `RailStillUp` for `force_off` and
`HostStillDrawing` for `off` - and `Always` for every other stage of
every other verb. A stage that has one does not go on the plane queue:
it becomes a watch (`client::StageWatch`) that waits for a SUMMARY
newer than the stage before it and then either queues the writes or
ends the job without them. The conditions differ in two more places,
which is the whole of the asymmetry between the two verbs:

- `runs_after_failure`: `force_off`'s cut follows the node-off sequence
  whatever that answered ("whatever its result"), and the sequence's
  result code is kept as the job's, so a sequence that really failed is
  still reported - with `rail_cut` beside it saying the node did end up
  off. A slot the plane says is `not_present` has no ENABLED bit, so
  that case needs no rule of its own: the watch skips the cut and the
  job reports `absent`.
- `cuts_when_unreadable`: a watch that times out without a fresh
  SUMMARY (`STAGE_WATCH_MS`, 3 s = three chances at 1 Hz) cuts for
  `force_off` and does not for `off`. A plane that goes away fails such
  a job at once instead, like any other.

Choices this section left open, and what was decided:
- **`rail_cut` is about the attempt, not the outcome.** It is set when
  the controller sends the cut stage, so an ack can read `failed` with
  `"rail_cut": true`: the cut went out and something around it did not
  work. The outcome field says whether it worked.
- **`force_off` is now a certain rail-off intent.** It no longer waits
  for a SUMMARY to decide what to remember (`may_cut_rail`): it ends
  with the rail down or it does not end Ok. `off` keeps the old
  pending-intent path, because either way is a real outcome for it. A
  job that ended with the rail cut is also inserted directly, so the
  re-apply can never bring such a node back.
- **`action_failed` carries no flag.** The ADR names the ack, the HTTP
  job result and `action_done`; the ack of a failed job carries
  `rail_cut` too (it is a `Reply` field), so nothing is lost.
  - **Amended 2026-11-26: it does carry both flags.** The reasoning
    above held only for a command whose ack is built where the job
    finishes. A command that was answered `accepted` has its final ack
    built out of the *event* by each transport
    (`mqtt::resolve_from_event`, `http::finished_reply`), and
    `JobLog::finish`'s own `Reply` is dropped by the firmware's main
    loop, so a flag that was not on `action_failed` never reached the
    operator - for the commonest case of all, a `force_off` with
    escalation `none`, which always ends `failed` with the rail down.
    `EventKind::ActionFailed` now carries `hard_cut` and `rail_cut` like
    `ActionDone`, both `#[serde(default, skip_serializing_if)]`, so a
    consumer that never saw them is unaffected and the JSON of a job
    that cut nothing is unchanged.
- **`HARD_CUT_TEXT` lost its parenthetical.** It now reads `rail cut,
  no shutdown`: `force_power_off` reports the same text on a node that
  does have a front panel, which made "(no front panel)" untrue.
- **The simulator had to learn standby draw.** A simulated slot drew
  its scenario load while its rail was up, host or no host, so a host
  that obeyed its button was indistinguishable from one that never
  did - and every `off` in the suite would have cut. `FakePlane` now
  draws `load_ma` while the fake host runs and `standby_ma`
  (`STANDBY_MA`, 100 mA = 4.8 W, between the two thresholds) while it
  does not; `set_standby` at a running level is how a test says "this
  node's front-panel cable fell out".
- **Not done:** `firmware/web` is the stale rev C UI and was left
  alone, so the two new verbs have no button yet;
  `docs/modbus_map.md` is generated and was already stale.

### A rail-on verb whose slot ends latched is not `done` (2026-11-25)
Decided by the user and implemented 2026-11-25, as described here.
`granite-proto`, plane-logic and plane-fd are untouched.

**What was wrong.** The plane answers `ok` to CTRL 0x40 as soon as the
write reaches the expander, and that is all it promises: the OFF line
is released. A slot whose trip latch is set, whose power limit tripped,
or whose whole unit the plane holds off (ADR 0005 decision 3) then
carries nothing - and the job reported `done` on a node that is dark.
On the bench that is exactly the case an operator meets: a module that
latches at switch-on (ADR 0002 decisions 7c and 7d).

**The rule.** After the stage that brings a rail up, the client looks
at the slot once more before it reports: on the first SUMMARY newer
than that stage (one second at most), `SlotStatus::TRIPPED`,
`SlotStatus::POWER_LIMIT_TRIPPED` or the unit's
`UnitStatus::HOT_SWAP_LATCHED_OFF` ends the job `JobOutcome::Failed`
with the latch's name - `slot latched: tripped`,
`power_limit_tripped`, `unit_latched_off` - whatever the plane's own
result code said. The four verbs that end with a rail that should be
carrying are checked: `on`, `power_on`, `cycle` and `clear_latch`
(`NodeCommand::checks_latch`).

**Where it lives.** The stage machinery of "`force_off` always ends
with the rail down" already had the piece this needs, so it was reused:
a third `plane::StageCondition`, `SlotUnlatched`, and the same
`client::StageWatch` waiting for telemetry newer than the stage. It is
the one condition that is checked *after* its stage rather than before
it and that queues no writes either way, which is why the client
installs it itself (`watch_for_latch`) and
`NodeCommand::stage_condition` never returns it. The latch travels to
the ack as `FinishedJob::latched: Option<SlotLatch>`, which is also
what makes the ack text the latch's name instead of `failed: ok`.

Choices this section left open, and what was decided:
- **The intended-off bookkeeping does not change.** A verb that asks
  for a rail still takes its node out of the set, whatever the outcome
  (the bench case of "a failed `on` still takes the node out"): the
  user asked for the rail, and a re-apply that cut it would fight
  them.
- **A watch that times out is not a latch.** No fresh SUMMARY inside
  `STAGE_WATCH_MS` leaves the outcome the plane's own result earned:
  an unreadable slot is no proof of a latch, and a plane that goes
  away fails the job on its own path. The verbs' deadlines grew by
  that window.
- **`on_all` is not checked.** It ends with a node-on per slot and one
  watch cannot answer for a set; its nodes are judged by their state
  and their faults in `state`. A per-node watch would be a second
  mechanism for the same thing and was not written.
- **The trip latch is named before the power-limit trip.** A trip pulls
  OV_KILL through the INA238's ALERT, so both bits are usually set
  together; the latch is what has to be cleared, so it is the name the
  operator gets.

**Tests.** granite-core: the ack, the `action_failed` event and the
node's own record carry `slot latched: tripped` and not the plane's
`ok`. granite-sim (`plane_client.rs`): a `power_on` on a slot whose
module holds OV_KILL low ends `failed` with `tripped` and the node
stays out of the intended-off set; a `power_on` on a node of a unit the
plane holds off ends `failed` with `unit_latched_off`; a clean slot
still reports `done`.

### `plane_log` answers from the fresh read (2026-11-25)
Decided by the user and implemented 2026-11-25, as described here.
This amends "Plane log readout" above, which answered from the cache.

**What was wrong.** `plane_log` armed a read and answered at once with
the lines the client already held, so the first reply was the ring as
it stood at the *last* read - one command behind. A `plane_log` is sent
precisely to see what the plane has written since.

**The rule.** The lines in the reply are a read taken for that command.
The dispatcher cannot do it - the plane link belongs to the task that
owns the client, and only that task may touch it - so the dispatcher
builds the payload from the cache, marks it `"stale": true` and returns
a `SideEffect::ReadPlaneLog { address, plane }`. The task that owns the
client (granite-fw's command loop, the simulator's `SimCore::dispatch`)
does the read with `PlaneClient::read_plane_log_now` before the ack
goes out and replaces the payload with `dispatch::plane_log_data`,
`"stale": false`. The payload gained that one field; `lines` and
`plane` are unchanged, and `GET /api/v1/planes/<n>/log` carries it too.

**Why not a deferred ack.** The brief asked for the ack to be completed
when the read lands, like a job, with a timeout and a stale fallback.
It was not built that way: a deferred ack has to carry the lines, and
the only path from the command loop to the MQTT worker is the event
bus, which would have meant an event carrying a whole log ring (or a
second ack channel) for a reply that is one bounded transaction away.
The synchronous read on the command path is the same shape as the
`accepted`-then-final ack from the operator's side - one ack, with the
fresh lines - and it needs no timer: the link's own retries bound it,
and a plane that does not answer gives `"stale": true` with the cache,
which is the fallback the brief asked for.

**What it costs.** One LOG block read (8 x 37 bytes at worst) on the
command path of the task that reads that link every 50 ms anyway. The
read is deliberately **not** rate-limited - an operator asking by hand
is not the fault storm `READ_PERIOD_MS` is there for - but it counts as
a read, so the automatic ones that follow keep their 3 s spacing. The
lines go through the same `PlaneLogState::accept` diff, so nothing is
reported twice on `.../log`.

**Tests.** granite-core: the dispatcher's own payload is the cache,
marked stale, plus the `ReadPlaneLog` effect. granite-sim
(`node_model.rs`): a line the plane writes after the client's last read
is in the *first* reply, and a plane that drops the transaction answers
with the cache and `"stale": true`.

### The re-apply does not answer its own cut (2026-11-29)
Implemented 2026-11-29. This refines "at most once per slot report" in
the expert answer above; the rule is unchanged, the trigger is sharper.

**What was wrong.** Bench, same session as the power cycle below: three
nodes took **six** `power_off` jobs and three `intended_off_reapplied`
events, and later, with the plane still flagging the loss, every
operator `power_off` was followed about a second later by a `power_off`
of the controller's own (`job-12`, `job-15`, `job-16` behind
`poff-58`, `poff-59`, `poff-60`). The slot was already off both times.

**Why.** The trigger is a slot report that says the rail is up on a
node the controller wants off. A report composed while a rail-off job
was running says exactly that - the rail *was* up - and it is applied
after that job's result, so `has_job_for` no longer held the re-apply
off and the client answered its own cut.

**The rule.** A slot report only triggers a re-apply when it was taken
at least `REAPPLY_SETTLE_MS` (500 ms, one plane cycle plus margin)
after the end of the last job on that node, on top of the two checks
that were already there (a report newer than the last attempt, and no
job in flight). It holds for any verb, not only a rail-off one: the
report that crosses a job's end says nothing about the state that job
left behind, and a verb that wanted the rail up has taken the node out
of the set anyway.

**Tests.** granite-sim (`plane_client.rs`): with the plane flagging the
loss, an operator `power_off` is one job and one cut, with no
`intended_off_reapplied` behind it.

### Boot policy and the intended-OFF set (2026-11-29)
Decided by the user and implemented 2026-11-29, as described here. This
amends "Boot policy" and fix 6 above, and settles the one case where
decision 2 and the intended-OFF re-apply asked for opposite things.

**What was wrong.** Bench, 2026-11-29: the 48 V went away and came back,
taking the controller and the plane with it. Node 57 was on; 58, 59 and
60 had been commanded off and were in the intended-OFF set; all four had
`boot_policy = on`. The plane booted and defaulted its slots on, the
re-apply cut 58, 59 and 60 as it should, and three seconds later the
boot policies switched all four back on. Worse than the rail: `on` is a
rail-on verb, so it took the three nodes *out* of the set, and the
operator's decision was gone for good - the next power loss would not
even have had anything to re-apply.

**The rule.** The intended-OFF set wins. When a plane boot makes the
policies due, a node that is in the set is left alone, whatever its
policy says:

- `on` is skipped. A node the operator last commanded rail-off stays
  off across a reset, a glitch or a site power loss, which is what this
  ADR has asked for since 2026-10-29 ("OFF slots go back OFF after any
  reset or glitch").
- `off` is skipped too. It would change nothing: the re-apply is
  already keeping that rail down, and a second rail-off verb on a slot
  that is already off is one more job and one more event for nothing.
- `leave` was never in the list.

The set is read at the moment the policies are applied, not when the
boot was seen: `BootPolicyWatch::due` takes it as an argument on every
call. So the order in which the controller reads the set back from NVS,
the plane reports its slots and the three-second settle time runs out
cannot change the answer.

A skipped policy leaves a warning in the log and nothing else - no job,
no ack, no event, no wire change: `boot policy on skipped, node 58
intended off`. Warn rather than info: the `log` topic publishes `warn`
and above by default, and a node kept dark against its policy is what
an operator, and later anomaly detection, should see (user, 2026-11-29).
That is deliberately quiet; an operator who wants the node back says so
with `on`, which takes it out of the set in the normal way.

**What it costs.** A node whose rail the operator cut does not come
back by itself after a site power loss, even with `boot_policy = on`.
That is the point of the decision, and it is the operator's own last
command; `on` (or `power_on`) brings it back and clears the intent in
one step.

**Tests.** granite-core (`boot.rs`): a node in the set is skipped and
one beside it is commanded, `off` is skipped as well, and a node that
joins the set during the settle time is skipped. granite-sim
(`node_model.rs`): a full power loss of plane *and* controller with the
set restored from NVS - the node nobody cut comes up, the node the
operator cut goes back off and stays off, and no `boot-<node>` job is
submitted for it.

### Still open
- The web UI (`firmware/web`) is unchanged and still speaks the rev C
  state payload; `docs/home-assistant.md` and `docs/modbus_map.md` are
  stale (the second is generated: `granite-sim modbus-map`).
- MQTT discovery for Home Assistant now that the node set is dynamic
  (the open question below).
