# The block switch: operator guide

The rest of the MQTT interface (topics, the command envelope, acks,
the other sections): `docs/mqtt.md`.

How to read and configure a block's Sodola SL902-SWTGW218AS through the
controller, over MQTT (or the HTTPS API, which takes the same
commands). Design and reasons: `docs/adr/0006-block-switch.md`. The
switch itself, its quirks and a stand-alone CLI: Granite infra
`docs/sodola.md` and `tools/sodola.py`.

Which units a controller image knows is a table in the image, one row
per (model, firmware) pair whose pages were captured and tested (ADR
0006 component 24). Today that is one row: `SL902-SWTGW218AS` on
`V200.1.8`, with writes allowed. Any other model or version is polled
and published while its pages parse and never written
(`switch_fw_unknown`); adding one is a controller update, and there is
no setting that forces writes.

Topics below use the bench prefix `granite/bench/granite-cb374b`;
replace it with your controller's `<prefix>/<device id>`. Examples use
`mosquitto_pub` / `mosquitto_sub` against a broker on 127.0.0.1.

## 1. The three rules

1. **`config_set` replaces the whole `switch` section.** It is not a
   patch. Every key you leave out goes back to its default
   (`enabled: false`, `manage: false`, empty `host`, empty `desired`
   ...). Always start from `config_get` and send the edited result back.
2. **`desired` lists are complete where the guide says so.** `vlans` is
   the full VLAN table: a VLAN not in it is deleted. `ports` is not:
   a port not listed is left alone.
3. **Nothing is kept until you confirm.** A `config_set` is applied to
   the switch's running config but not saved. `config_confirm` saves
   it; `config_revert`, or 300 s without a confirm, undoes it.

## 2. Watch while you work

Keep this running in a second terminal:

```sh
mosquitto_sub -h 127.0.0.1 -v \
  -t 'granite/bench/granite-cb374b/event' \
  -t 'granite/bench/granite-cb374b/ack/#'
```

Every command gets an ack on `.../ack/<id>`; what the switch worker
then does arrives as events (`kind:"switch"`, section 7).

## 3. Turning it on

### Read-only (monitoring)

```sh
mosquitto_pub -h 127.0.0.1 -t granite/bench/granite-cb374b/cmd -m '
{"v":1,"id":"sw-on","action":"config_set","args":{"section":"switch","config":{
  "enabled":true,"manage":false,
  "host":"192.168.64.241","mac":"1c:2a:a3:24:26:7e","uplink_port":9}}}'
mosquitto_pub -h 127.0.0.1 -t granite/bench/granite-cb374b/cmd -m \
  '{"v":1,"id":"sw-on-ok","action":"config_confirm"}'
```

The controller logs in, polls, and fills `state.switch` (section 8).
With `manage: false` it never POSTs anything but the login.

### Read-write

Same, with `"manage": true`. Only then is `desired` applied and are
the write commands (`switch_port`, `switch_save`, ...) accepted.

The switch password is not in this section; it is a controller secret
(default `admin`, ADR 0006 component 19, rotation not built yet).

## 4. The `switch` section, every key

A controller that serves two blocks has a second switch in a section of
its own, `switch2`, with exactly these keys: section 12.

| Key | Default | Meaning |
|---|---|---|
| `enabled` | `false` | Talk to the switch at all. |
| `manage` | `false` | Allow writes. Without it `desired` is ignored and write commands are refused. |
| `host` | `""` | Management address. Empty = do not poll. |
| `mac` | `""` | The switch's MAC from provisioning. If set and the switch reports another MAC, the controller stops after `info.cgi` and raises `switch_mismatch`. Empty = no check. |
| `user` | `"admin"` | Login user. |
| `uplink_port` | `9` | Protected port (section 6). `0` = none. A port the switch in front of the controller has not got counts as none and is logged. |
| `enforce` | `false` | On drift, put `desired` back by itself (and save). Not while a change is staged. Off: drift is only reported. |
| `poll.stats_s` | `5` | Link state and counters. |
| `poll.info_s` | `60` | Uptime, firmware, MAC; a falling uptime = switch rebooted. |
| `poll.mac_s` | `120` | MAC table walk (also after a link change). |
| `poll.drift_s` | `600` | Compare the switch with `desired` (only with `manage`). |
| `poll.counters_s` | `60` | How often `.../switch/counters` is published. |
| `desired` | `{}` | What the switch should look like (below). |

### `desired`

Every key is optional. Absent = not managed, left as it is.

| Key | Type | Meaning |
|---|---|---|
| `vlans` | list of `{id, name}` | **The complete VLAN table.** Ids 1-4094, names up to 14 characters. A VLAN not listed is deleted, after no port uses it. VLAN 1 is never deleted. Leave the key out to not manage VLANs at all. |
| `ports` | list of port objects | Per-port settings, only for the ports listed. |
| `jumbo` | number | Max frame size: `1522`, `1536`, `1552`, `9216`, `10000`, `12000`, or `0` for off. |
| `storm` | object | Storm control (below). |
| `loop` | `"off"` / `"loop"` / `"stp"` | Loop prevention. Turning STP on flaps the uplink for about 10 s. |
| `ip` | object | The switch's management address (below). Applied last. |

Port object (only `port` is required; every other key is managed only
when present):

| Key | Values | Meaning |
|---|---|---|
| `port` | 1-9 | Port 9 is the SFP+. |
| `mode` | `"access"` / `"trunk"` | |
| `vlan` | VLAN id | Access VLAN. Required with `mode: "access"`. |
| `native` | VLAN id | Untagged VLAN of a trunk. Required with `mode: "trunk"`. |
| `allowed` | list of ids | Tagged VLANs a trunk carries. The native VLAN is always added. |
| `enabled` | bool | Admin state. |
| `speed` | `"auto"`, `"10m"`, `"100m"`, `"1g"`, `"2.5g"`, `"10g"` | `10g` only on port 9; `10m` not on port 9. |
| `node` | node id | Which node is cabled here. A statement, never written to the switch; used by `switch_port {"node":N}`. |

`storm`: `{"ports":"1-8", "bcast_kbps":N, "mcast_kbps":N,
"unknown_ucast_kbps":N, "unknown_mcast_kbps":N}`. `ports` is a range
list (`"1-4,7"`); each limit is optional and left alone when absent.
The switch's form fields for the two "unknown" limits look swapped
against its own labels; the controller follows the labels (TODO in
infra `docs/sodola.md`: confirm with traffic).

`ip`: `{"mode":"static","addr":"192.168.64.241/24","gw":"192.168.64.254"}`
or `{"mode":"dhcp"}`. The controller follows the switch to the new
address for its verify step, and back when the change is undone. While
`host` still names the old address, a switch that stops answering is
tried on both. Get this wrong and confirm it, and only a
console on the switch or a factory reset brings it back: let the
confirm window run out instead if the switch stops answering.

A `config_set` that breaks one of the rules above is refused as a whole:
the ack has `"ok":false` and every problem in `error`. Nothing is
staged.

## 5. The cycle: stage, look, confirm (or not)

```
config_set ----> ack "staged"
                 event config staged
                 event switch_reconciled  (detail: the ops applied)
                 ... the switch now runs the change, NOT saved ...
config_confirm -> ack "confirmed", data ["switch"]
                 event switch_saved        (now in the switch's flash)
  or
config_revert --> ack "reverted"
  or 300 s pass   event switch_reverting  (detail: the undo ops)
                 event switch_reverted     detail "undo"
                 event config reverted     detail "reverted on request"
                                                or "not confirmed in time"
```

- The window is `net.t_confirm_s` (default 300 s), shared with any other
  staged section (`net`, `mqtt`, `sec`): one confirm or revert closes
  them all, and the ack's `data` lists which.
- The undo plans from what the switch has now back to the last
  confirmed state, however many changes were staged since. If the switch cannot be reached, or the undo does
  not read back right, the controller reboots the switch instead
  (`switch_reverted` detail `"reboot"`): every port drops for about 3 s
  and the switch comes back with its last saved (= last confirmed)
  config.
- A save that fails after a confirm is tried again every minute, and an
  undo that fails every 10 s, for as long as the switch answers. A
  change staged while a save is owed is applied after that save.
- Nothing is ever saved to the switch before a confirm, so power-cycling
  the switch is always a valid way back too.

## 6. Protected ports

The uplink (`uplink_port`) and the port the controller's own MAC is
seen on are protected: a VLAN or admin-state change to them is refused
(`switch_refused` event with the reason) and the rest of the change is
applied. While the controller has not found its own MAC in the table
yet, every port counts as protected for those changes.

`desired` cannot override this. A one-off command can: `switch_port`
with `"force": true`.

### The management VLAN (VLAN 1)

The switch has no management VLAN setting: its CPU, and with it the web
UI the controller talks to, answers in VLAN 1. So VLAN 1 is the
management VLAN of a block, and the same two ports are the only ones
allowed in it: the uplink and the controller's own port. A node port
never carries VLAN 1 - a node that reaches the web UI can reconfigure
the block it lives in. What the ToR does with the uplink's untagged
traffic (mapping it into its own management VLAN with the port's PVID)
is the ToR's business.

"Carries VLAN 1" is any of: access VLAN 1, trunk with native 1, trunk
with 1 in its allowed list.

Two things act on it:

- **At config time**: a `desired.ports` entry that names a `node` and
  puts that port in VLAN 1 is rejected (`config_set` is refused with
  `switch.desired.ports[N]: a node port may not carry VLAN 1 ...`). The
  `node` label is your own statement that the port is a node port; an
  entry without it could be the uplink or the controller's own port, so
  it is not judged.
- **At run time**: every port that carries VLAN 1 and is neither the
  uplink nor the controller's own port is listed in
  `state.switch.mgmt_exposed`, with a `switch_mgmt_exposed` event on
  change and `switch_mgmt_closed` when the list becomes empty. Nothing
  is reported while the controller has not found its own port: there is
  no telling which port to exempt. A fresh or factory-reset unit has
  VLAN 1 on every port, so expect the full list there.

Report only, like drift: the controller never moves a port out of VLAN
1 by itself, and a revert may put VLAN 1 back on every port. The fix is
a desired state that makes the node ports access ports in a data VLAN:

```json
"vlans":[{"id":1},{"id":100,"name":"data"}],
"ports":[{"port":1,"mode":"access","vlan":100,"node":1},
         {"port":2,"mode":"access","vlan":100,"node":2},
         {"port":9,"mode":"trunk","native":1,"allowed":[1,100]}]
```

A node on a *trunk* is closed the same way: a trunk carries its native
VLAN and the VLANs in `allowed`, and VLAN 1 only when one of the two
names it. So `{"port":2,"mode":"trunk","native":200,"allowed":[300,400]}`
is a trunk without the management VLAN.

## 7. Recipes

All recipes show only `desired`; wrap it in the full section (rule 1).
A complete message for the first one:

```sh
mosquitto_pub -h 127.0.0.1 -t granite/bench/granite-cb374b/cmd -m '
{"v":1,"id":"r1","action":"config_set","args":{"section":"switch","config":{
  "enabled":true,"manage":true,
  "host":"192.168.64.241","mac":"1c:2a:a3:24:26:7e","uplink_port":9,
  "desired":{
    "vlans":[{"id":1},{"id":100,"name":"data"},{"id":200,"name":"backend"},
             {"id":300,"name":"storage"}]}}}}'
```

then `{"v":1,"id":"r1-ok","action":"config_confirm"}`.

**Add a VLAN** - add it to `vlans`, keep the others (a missing one is
deleted):

```json
"vlans":[{"id":1},{"id":100,"name":"data"},{"id":200,"name":"backend"},{"id":300,"name":"storage"}]
```

**Remove a VLAN** - drop it from `vlans`, and move every port that uses
it in the same change. The VLAN is deleted after the ports moved:

```json
"vlans":[{"id":1},{"id":100,"name":"data"},{"id":200,"name":"backend"}],
"ports":[{"port":7,"mode":"trunk","native":1,"allowed":[1]}]
```

**A node on an access port**:

```json
"ports":[{"port":3,"mode":"access","vlan":100,"node":3}]
```

**A node on a trunk** (untagged 100, tagged 200 and 300):

```json
"ports":[{"port":3,"mode":"trunk","native":100,"allowed":[200,300],"node":3}]
```

VLAN 1 is not on this trunk because nothing names it (section 6, "The
management VLAN"). The uplink's entry must name it, as `native` or in
`allowed`.

**Disable a port** (persistent, through config):

```json
"ports":[{"port":4,"enabled":false}]
```

For a quick, temporary disable use the command in section 8 instead.

**Force a speed**: `"ports":[{"port":2,"speed":"1g"}]`; back to
`"auto"` the same way.

**Jumbo frames**: `"jumbo":9216`; off: `"jumbo":0`.

**Storm control on the node ports**:

```json
"storm":{"ports":"1-8","bcast_kbps":10000,"unknown_ucast_kbps":50000}
```

**Loop detection**: `"loop":"loop"`.

**Stop managing something**: remove its key. The switch keeps whatever
it has; the controller just stops looking at it.

## 8. Commands

On `.../cmd`. All need `enabled` and `manage`; the ack is `accepted`,
the outcome comes as events.

With two switches, every command below takes an optional
`"switch": 1` or `"switch": 2` to say which one it means (section 12).

| Action | Args | Does |
|---|---|---|
| `switch_port` | `{"port":N}` or `{"node":N}`, `"enabled":bool`, optional `"force":true` | Enable or disable one port now. Not saved: lost on a switch reboot unless followed by `switch_save`. `node` needs `"node"` on that port in `desired`. |
| `switch_save` | - | Write the switch's running config to its flash. Refused while a staged change is on the switch: `config_confirm` saves that one. |
| `switch_reconcile` | - | Apply `desired` again now (never saves). |
| `switch_reboot` | `"confirm":"<device id>"` | Reboot the switch: every port down about 3 s, unsaved changes lost. |
| `switch_factory_reset` | `"confirm":"<device id>"` | Back to 192.168.2.1, admin/admin. The controller loses it until it is provisioned again. |
| `config_get` | `{"section":"switch"}` | The section as it runs now, a staged change included. |
| `config_confirm` / `config_revert` | - | Section 5. |

Example:

```sh
mosquitto_pub -h 127.0.0.1 -t granite/bench/granite-cb374b/cmd \
  -m '{"v":1,"id":"p4off","action":"switch_port","args":{"port":4,"enabled":false}}'
```

## 9. What the controller publishes

`.../state` (retained) has `switch`:

```json
{"reachable":true,"fw":"V200.1.8","uptime_s":5369,"mac":"1C:2A:A3:24:26:7E",
 "managed":true,"last_reconcile":343212,"mgmt_exposed":[3,4],
 "ports":[{"port":7,"enabled":true,"link":false,"speed":"auto",
           "vlan_mode":"access","vlan":300,"node":7,"bound_node":7,
           "macs":["..."]}],
 "bindings":[{"node":7,"port":7,"macs":["52:54:00:44:C5:3E"],
              "since_ms":343212,"by":"link"}],
 "node_mismatch":[]}
```

`drift` (what differs from `desired`), `mgmt_exposed` (the ports in
VLAN 1 that should not be, section 6), `bindings`, `node_mismatch` and
`last_reconcile` are left out when empty, as are a port's `bound_node`
and the flags `managed`, `mismatch` and `fw_unknown` when false. A
second switch is `switch2` next to it, same shape, left out while the
`switch2` section is off (section 12).

### Which node is on which port

`node` on a port is what you wrote in `desired`: a cabling statement.
`bound_node` is what the controller **proved**, and `bindings` is the
same map in one list (ADR 0006 component 22).

A binding is made from the controller's own power actions: on every
`on`, `off`, `cycle`, `on_all`, `power_on` or `power_off` that
succeeded, the port whose link appears, disappears or changes speed
within 20 s of the action is that node's port. `macs` are what the
switch's table holds there - several is normal (a BMC on a shared NIC
plus the PXE NIC), and the machine's own scan decides which one booted.
A node whose NIC keeps link while the host is off gives no edge; for
those a MAC that appears on a port within 120 s of the power-on binds
instead (`"by":"mac"`), which waits for the host's first frame.

It is a check, not discovery, and it refuses to guess: a staggered
`on_all` over several nodes, two actions overlapping, or two ports
moving at once binds nothing. The uplink and the controller's own port
never bind. So the map fills in as nodes are powered one at a time, and
a fresh controller publishes none until then; it lives in RAM and is
never configured.

`node_mismatch` lists the ports where the two disagree, which is the
one to watch: it means the cabling is not what `desired` says. Three
power-ons of one node that move nothing, while other nodes do bind,
raise `switch_node_unbound`; nothing binding at all raises
`switch_mismatch` (wrong switch, or the block is cabled into another
block's switch).

`.../switch/counters` (the second switch: `.../switch2/counters`; not
retained, every `poll.counters_s`) is
`{"v":1,"ts":<ms>,"interval_ms":N,"ports":[...]}`, and each port entry
has `tx_packets`, `rx_packets`, `tx_bytes`, `rx_bytes` (totals since the
switch's last clear) plus `tx_pps`, `rx_pps`, `tx_bps`, `rx_bps` over
the interval. The rate keys are left out when there is nothing to
compare with (the first reading, `interval_ms` 0) and for a port whose
counter went down, which is a counter reset and not a negative rate.
The switch counts good frames only; there are no error or drop
counters.

Events (`.../event`, `kind:"switch"`, the name in `what`):

| `what` | When |
|---|---|
| `switch_port` | A port's link went up or down, or its speed changed. |
| `switch_reachable` / `switch_unreachable` | First good poll / three failed polls in a row, also for a switch that never answered since the controller started. |
| `switch_reboot` | The switch rebooted (asked for, or seen from its uptime). |
| `switch_factory_reset` | A `switch_factory_reset` went through; the controller drops everything it knew about the unit. |
| `switch_reconciled` | A change was applied; `detail` lists the ops. |
| `switch_saved` | Written to the switch's flash. |
| `switch_reverting` / `switch_reverted` | An undo is applied / done (`undo` or `reboot`). |
| `switch_drift` | The switch no longer matches `desired` (someone used its web UI?). |
| `switch_mgmt_exposed` | Ports outside the uplink and the controller's own port carry VLAN 1; `detail` lists them (`"3,4"`). |
| `switch_mgmt_closed` | None does any more. |
| `switch_node_bound` | A power action proved which port a node is on; `detail` says whether a link edge or a MAC proved it. |
| `switch_node_moved` | A bound node turned up on another port: the cable moved. |
| `switch_node_unbound` | Three power-ons of that node moved no port while others bound: its cable is elsewhere, or nowhere. |
| `switch_node_mismatch` | What was proved is not what `desired` labels the port with; `detail` has both. Also `node_mismatch` in the state. |
| `switch_refused` | An op or command was refused; `detail` says why. |
| `switch_mismatch` | The switch's MAC is not `switch.mac`. |
| `switch_fw_unknown` | The switch's model and firmware (the `detail` says which) have no verified profile in this image: monitored while its pages parse, never written. |

`switch_unreachable` and `switch_mismatch` / `switch_fw_unknown` also
set Modbus fault bits (`docs/modbus_map.md`). With two switches a bit
stands while either switch has the condition and clears when neither
has; the event says which one (section 12).

## 10. Troubleshooting

| You see | Means / do |
|---|---|
| Ack `"switch.manage is false ..."` | Set `manage: true` (whole section, rule 1). |
| A VLAN disappeared after a change | It was not in `vlans` (rule 2). Re-add it, or revert before confirming. |
| `host` or `mac` went empty | The `config_set` left them out (rule 1). |
| `switch_refused` on port 9 | Uplink protection (section 6). |
| Change undone after 5 minutes | No `config_confirm` was sent. |
| `switch_mismatch` | Wrong switch at `host`, or `mac` mistyped. Also raised when three power actions bound no node at all: the switch answers, but no node of this block is on it. |
| `switch_fw_unknown` | This controller image has no verified profile for that model and firmware. Monitoring still works; writes are refused. A profile is part of the image, so enabling the unit is a controller update, not a setting (ADR 0006 component 24). |
| `switch_refused` `"... has no port N"` | The port exists in `desired` but not on the switch this image fingerprinted. Fix `desired`, or the unit is not the one you think. |
| `state.switch.reachable` false | Wrong `host`, switch off, or not on a subnet the controller can reach; the switch has no management VLAN setting. |
| `switch_mgmt_exposed`, or `mgmt_exposed` in the state | Those ports carry VLAN 1, the switch's management VLAN: whatever hangs there can reach its web UI. Nothing is written for it; make them access ports in a data VLAN (section 6, "The management VLAN"). A fresh unit has VLAN 1 everywhere. |
| `switch_node_mismatch`, or `node_mismatch` in the state | The port a node's own power action moved is not the port `desired` gives it. Re-read the cabling before you trust the labels: either swap the `node` labels or move the cable. |
| `bindings` stays empty | Nothing was powered since the controller started (the map is RAM only), or every action was ambiguous: `on_all` over several nodes binds nothing. Power one node at a time. |
| `switch_node_unbound` | That node's port never moves with its power. Its cable is on another switch, on the uplink's ToR, or nowhere. |
| `config_set` refused with `a node port may not carry VLAN 1` | A `desired.ports` entry with a `node` puts that port in VLAN 1. Give it a data VLAN, or drop the `node` label if that port really is the uplink or the controller's. |
| Someone used the switch web UI | Expect `switch_drift`; with `enforce: false` nothing is put back. Avoid the web UI on a managed switch: it shares paging state with the controller's MAC walk. |

## 11. Not built yet

Password rotation and config backup (ADR 0006 components 19, 20),
rate limits, port isolation, LAG, mirroring and IGMP as `desired`
keys. For those, use infra `tools/sodola.py` directly.

The read endpoints of component 23 are built: `GET
/api/v1/switch/ports` and `GET /api/v1/switch/hosts`, both switches in
one reply, the same data as `state.switch` and `state.switch2`. What
is left of that component is the provider's own side (`Drv::Granite`
in my_metal). The port binding of component 22 is built too (section
9, "Which node is on which port"); the two routes report the
installer's `node` label, and the binding is in `state.switch`.

A third switch: two is the limit, which is what 16 nodes on one
controller needs (ADR 0006 component 26).

## 12. A second switch (`switch2`)

A controller serves up to 64 nodes and a switch has 8 node ports, so a
controller that serves two blocks (nodes 1-8 and 9-16) has two block
switches. The second one is the section `switch2`, disabled by default.
A controller with one switch needs nothing from this section: leave it
alone and everything above is what you get.

`switch2` has the same keys as `switch` (section 4), its own password
slot, and is staged and confirmed the same way (section 5) - one
section per switch, so a change to one never re-applies or reverts the
other. Everything else is per switch too: profile, pairing, uplink and
protection, drift, snapshot and revert, VLAN 1 exposure, reachability
and backoff. The address and MAC come from provisioning like the first
switch's; nothing is discovered.

```sh
mosquitto_pub -h 127.0.0.1 -t granite/bench/granite-cb374b/cmd -m '
{"v":1,"id":"sw2","action":"config_set","args":{"section":"switch2","config":{
  "enabled":true,"manage":true,
  "host":"192.168.64.242","mac":"1c:2a:a3:24:26:7f","uplink_port":9,
  "desired":{"vlans":[{"id":1},{"id":100,"name":"data"}],
             "ports":[{"port":1,"mode":"access","vlan":100,"node":9},
                      {"port":2,"mode":"access","vlan":100,"node":10},
                      {"port":9,"mode":"trunk","native":1,"allowed":[1,100]}]}}}}'
```

then `{"v":1,"id":"sw2-ok","action":"config_confirm"}`.

**Node labels are the whole map.** They are controller node numbers
(1-64), so the second block's ports are labelled 9-16 when it is plane
1. Nothing ties a switch to a plane.

**Refused at config time** while both sections are enabled: the same
`host`, the same non-empty `mac`, or the same `node` in both
`desired.ports` lists. Whichever section you were writing is refused as
a whole, and nothing is staged.

**Commands** take an optional `"switch": 1` or `"switch": 2`:

```sh
mosquitto_pub -h 127.0.0.1 -t granite/bench/granite-cb374b/cmd \
  -m '{"v":1,"id":"sv2","action":"switch_save","args":{"switch":2}}'
```

Without it, a command that names a `node` goes to the switch whose
`desired.ports` labels that node, and any other command goes to switch
1. `"switch":2` while `switch2` is disabled is refused
(`the switch2 section is not enabled`). A node neither switch labels
goes to switch 1, where the verb refuses it (`no switch port is bound
to node N`): name a port with `args.port` instead.

**Reports**: `state.switch2` beside `state.switch`, same shape, left
out while the section is off; counters on `.../switch2/counters`; and
events from the second switch carry `"switch":2`:

```json
{"v":1,"ts":812340,"kind":"switch","what":"switch_port","switch":2,
 "port":1,"node":9,"detail":"link up at 2.5G, admin enabled"}
```

An event from the first switch has no `switch` field, so nothing that
reads the first switch today has to change. The Modbus fault bits are
shared between the two: raised while either switch has the condition,
cleared when neither has.

**One thread serves both**, in turn, so a switch that does not answer
delays the other by one request timeout per attempt (the backoff
spaces those out). Two managed switches is twice the polling on one
slow web server; the poll periods are per section if you want the
second one slower.
