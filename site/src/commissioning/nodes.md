# Nodes and boot policy

A node is a slot on a power plane: the slot's hot-swap rail, the
motherboard's PWR and RST buttons, and its power LED all sit on the
plane, and the plane runs every press and every sequence itself. The
controller finds the planes, gives each node its number, and keeps
what the operator decides about a node: its name, its boot policy,
whether its LED can be trusted, and how far an `off` may escalate.

The `nodes` section holds these settings (`PUT
/api/v1/config/nodes`, or `config_set` over MQTT). Changes are saved directly
(no confirm step) and take effect with the next command: the per-node
settings are read every time a verb is sent, so nothing needs a
reboot. The probe names, the probe period, `vin_trim` and the VIN
window are applied on the next sensor read.

## Node ids come from the planes

Every plane has an address strapped on the board, 0x30 to 0x37, so up
to eight planes share the plane link. A plane has eight slots, 0 to 7,
two per unit board. The node id is fixed by the two:

```text
node id = 8 x (plane address - 0x30) + slot + 1
```

| Plane address | Plane | Slots 0..7 are nodes |
|---|---|---|
| 0x30 | `plane0` | 1..8 |
| 0x31 | `plane1` | 9..16 |
| 0x32 | `plane2` | 17..24 |
| ... | ... | ... |
| 0x37 | `plane7` | 57..64 |

There is no table that maps slots to ids, and no way to renumber a
node. A node keeps its id across controller and plane reboots, across
re-discovery, and across a plane swap with the same straps. If a frame
numbers its nodes left to right, strap the planes in frame order; the
names carry whatever labels the site uses.

A slot without a module, or behind a unit board that is not on the
chain, is not listed in the state payload. Its settings are kept
anyway, so a plane that is unplugged for a day comes back with the
names and policies it had.

## Changing a plane's address

Changing SW1 on a plane that is already in use gives its slots new node
ids. The controller keeps everything by node id, and nothing follows a
plane to its new address:

- The node settings (name, boot policy and the rest, see
  [Per node](#per-node)) stay on the old ids. The new ids start with the
  defaults: `boot_policy` `leave`, no name.
- The intended-off memory (the nodes last commanded rail-off, see
  [Controlling nodes](../operation/nodes.md)) stays on the old ids too.
  A plane that is switched off to change its address loses its own
  record of which slots were off, so it comes back with every slot
  that holds a module **on**, and nothing turns the new ids off again.
- The old address raises `plane_lost` and drops out of `planes`.

To move a plane, for example from 0x37 (nodes 57-64) to 0x30 (nodes
1-8):

1. Note the settings and which nodes are off at the old address
   (`GET /api/v1/config/nodes`, `GET /api/v1/state`).
2. Switch the plane's core off (its XT30, or the branch breaker), set
   SW1, switch it on again. The core reads SW1 only when it starts.
3. Switch off the nodes that should be off, under their new ids
   (`POST /api/v1/nodes/<id>/power_off`, or `off` for a node with a
   running host).
4. Write the settings under the new ids and leave out the old entries
   (`PUT /api/v1/config/nodes` replaces the whole list, see
   [Per node](#per-node)).
5. Take the old ids out of the intended-off memory: send `power_on` to
   each old id that was off. With no plane there, the controller
   answers `cleared` and nothing goes to a plane (controller firmware
   from master after 2026-11-29; older firmware refuses it with "node
   58 is on plane 7 which is not present"). An old id that was not in
   the memory gets that refusal as before.

Skip steps 4 and 5 and the old entries come back to life when a plane
is strapped to the old address again: its nodes get the old names and
boot policies, and the ones still in the intended-off memory are cut
after that plane's next power loss.

## Verify every plane and node first

Cable the planes, power the frame, and read `GET /api/v1/planes` and
`GET /api/v1/state`. (The setup page has not caught up with the plane
model yet: in the current firmware its node table still shows the rev C
columns, so use the API, or `mosquitto_sub` on the `state` topic, for
this check.) For each plane check:

| What you see | Meaning |
|---|---|
| The plane is listed with its number, `type`, `firmware` and `bus_v` | Good. The controller found it at boot or on the 10 s re-scan of the missing addresses. |
| A plane is missing | Its address straps, the link ribbons and the termination caps on the last unit, or the plane itself. A plane that answered once and then stopped raises a `plane_lost` event and drops out of `planes` (and of Modbus input register 15). |
| An `address_collision` event | One address keeps answering with corrupt frames, usually because two planes are strapped the same. Re-strap one. |
| A unit board shows `present: false` | The chain joint to that unit board (plug fully home, board screwed down; for unit 1, the W_CHAIN ribbon from the core). Its two slots are not nodes until it answers. |

Then for each node:

| What you see | Meaning |
|---|---|
| `power` `on`, `host` `on`, and the board really is running | Good. |
| `power` `on`, `host` `off`, and the board really is running | The PLED wires are not connected, swapped with the switch wires, or the motherboard drives too little current. Without the LED, `on` and `off` cannot tell what the host does. Fix the cable, or set `led_sense` to false for that node. |
| `power` `on`, `host` `sleep` | The LED blinks: the host sleeps. |
| `power` `on`, `host` `unknown`, and a board is cabled to the slot | The LED reads dark and the slot draws less than `host_detect_w` (default 3.0 W), so nothing says a node is there at all: the module alone idles at about 2 W. Either the board draws almost nothing in standby (lower `host_detect_w`, or set it to `0` to let the LED decide alone) or the PLED and 48 V cabling needs a look. |
| `power` `on`, `host` `unknown`, and the slot is empty | Expected. An empty slot with the rail on looks exactly like a dark LED to the opto, so the controller says `unknown` rather than claiming a host is off. |
| `power` `off` | The rail is down, and the host with it. `host` is `unknown` while the rail is off. |
| `power` `fault` | The slot latched or tripped; `faults` names why. See [Controlling nodes](../operation/nodes.md). |
| A node you expected is not listed | No module in that slot, or its unit board is missing. |

Send `on` and `off` to one node (`POST /api/v1/nodes/<id>/on`) and
watch `power` and `host` follow. Every command and its outcome is an
event and visible in the Maintenance log. Do this for every node
before sealing; a cable mistake is cheap now and expensive later.

## Per node

The section holds a list of entries keyed by node id. A node with no
entry uses the defaults below, so a new controller needs no entries at
all. An entry for an id outside 1..64 is dropped when saved.

| Setting | Values | Default | Meaning |
|---|---|---|---|
| `node` | 1..64 | | The node id the entry is for. |
| `name` | text | `node<N>` | Shown on the page and in the state payload. Empty means the default. |
| `boot_policy` | `leave`, `on`, `off` | `leave` | What to send the node once after its plane boots (not after a controller restart, and not on a node you switched off by hand). See below. |
| `led_sense` | bool | `true` | Whether the plane's reading of the host LED is trusted. With `false`, `on`, `cycle` and `on_all` do not wait the usual 15 s for the light: the plane waits only its own minimum settle time before it presses PWR. |
| `front_panel` | bool | `true` | Whether PWR, RST and the power LED are cabled at all. With `false` the node is switched by its rail: `on` powers it up, `off`, `force_off` and `cycle` cut it (the ack says "rail cut, no shutdown"), `reset`, `press` and `force_button_off` are refused, `host` stays `unknown`, and `led_sense` is ignored. For a node whose BIOS powers it on after AC loss. |
| `t_soft_off_s` | seconds, 1..3600 | 120 | How long `off` waits for the host to go dark after the short PWR press before it escalates. `0` means the default; anything above 3600 is clamped to 3600. |
| `escalation` | `none`, `hold`, `hold_then_cut` | `hold_then_cut` | How far `off` goes when the host stays lit after `t_soft_off_s`, and whether `force_off` holds PWR before its cut. `none`: no hold; `off` stops and fails. `hold`: hold PWR 5 s; `off` leaves the rail alone. `hold_then_cut`: hold PWR 5 s, then `off` cuts the rail if the LED is still on or the slot still draws more than `host_running_w`. |

The escalation never keeps `force_off` from cutting. Whatever the
setting, `force_off` ends with the rail down: with `hold` or
`hold_then_cut` the plane holds PWR for 5 s first, with `none` there is
no hold, and then the controller cuts the rail whenever the slot still
reports it enabled. A board that obeyed the hold loses its standby
power too (BMC, wake-on-LAN). `force_button_off` is the hold without
the cut, for a node where that matters; see
[Controlling nodes](../operation/nodes.md).

`PUT /api/v1/config/nodes` replaces the whole section, and a field
left out takes its default, so send every entry you want to keep:

```sh
curl -sk -H "Authorization: Bearer $T" -X PUT -d '{
  "nodes": [
    {"node": 1, "name": "db-1", "boot_policy": "on"},
    {"node": 9, "name": "web-1", "t_soft_off_s": 300, "escalation": "hold"},
    {"node": 12, "led_sense": false}
  ],
  "plane_update": "manual",
  "probes": [{"rom": "28ff000000000001", "name": "inlet"}],
  "t_probe_s": 10, "vin_trim": 1.0, "vin_min_mv": 10000, "vin_max_mv": 14000,
  "host_detect_w": 3.0, "host_running_w": 15.0
}' https://granite-37adc7.local/api/v1/config/nodes
```

## Boot policy

The policies run once per **plane** boot, three seconds after the
controller sees it, which is long enough for that plane's slot reports.
Each node of that plane whose policy is not `leave` gets one command
with the id `boot-<node>`:

| Policy | Command | Effect |
|---|---|---|
| `leave` | none | The node is never touched. |
| `on` | `on` | Rail on if it is off, then a PWR press if the host stays dark. A running node is left alone. |
| `off` | `off` | Soft shutdown of the host, escalating per the node's setting. `off` means "shut the host down": a node whose host is already dark keeps its rail up, unless the slot still draws more than `host_running_w` with the default escalation, in which case the rail is cut. |

On a node with `front_panel` false, `on` and `off` are the rail:
boot policy `on` switches the rail on and `off` cuts it.

What counts as a plane boot:

| Event | Policies run? |
|---|---|
| A plane the controller is watching reboots (watchdog, `plane_reboot`, a plane firmware update): its boot count moves | yes, for the nodes of that plane |
| A plane loses its own power and comes back reporting `intended_state_lost` | yes |
| The frame is powered up cold, controller and planes together | yes: the planes report the lost state and have just booted |
| **The controller alone restarts** (firmware update, API `reboot`, crash, watchdog) while the planes keep running | **no** |
| A plane is unplugged and plugged back in with the same boot count and no power loss | no |

That is ADR 0004's rule: the planes hold their own state, so a
controller restart moves nothing. A plane found with its power-loss
flag already up but an uptime of more than a minute is not treated as a
fresh boot either - that flag stays up until the plane is reset, and
the policies must not run again on every controller restart.

Only the nodes the booting plane reports as present get their
command; a slot without a module is skipped, not refused. A node whose
plane is not there gets nothing until that plane boots.

A node you have switched off by hand is skipped as well, whatever its
policy says: the controller remembers every node it last commanded
rail-off (`off` that had to cut, `force_off`, `power_off`) and that
memory outlives a power loss, so a node you cut stays cut. The log says
so once per boot, as a warning (shown at the default `sys.log_level`): `boot policy on skipped, node 58 intended off`. Give
the node `on` (or `power_on`) when you want it back - that is also what
clears the memory. See
[Nodes that stay off](../operation/nodes.md#nodes-that-stay-off).

Boot policy `on` is what brings a frame back after a site power loss
without anyone logging in. Boot policy `off` shuts a host down every
time its plane boots, which is rarely what you want; on a node that is
already in the "stays off" memory it does nothing at all.

## Plane firmware updates

Leave `plane_update` at `manual`. A plane core gets its firmware on the
bench, over SWD, before it goes into the plane (see
[Flash a plane core over SWD](flash-core.md)), and later images go the
same way. The cores built so far (STM32G070) take no update over the
link, and the controller cannot update a plane yet: it carries no
plane image and has no command that starts a plane update. Until that
changes the setting has no effect: it is stored and shown in
`GET /api/v1/planes` as `update_policy`, and `auto` behaves exactly
like `manual`. What the two values are meant to do once link updates
exist is in [Firmware updates](../operation/firmware-updates.md#plane-firmware-updates).

## Probes

The probe table lists the DS18B20 sensors by 64-bit ROM id. Up to eight
slots. Give each a name (`inlet`, `outlet`, `plane 1 heatsink`) and the
name travels into the state payload and the rules. The read period
(`t_probe_s`, default 10) is shared by all probes.

"Scan the 1-wire bus" (`POST /api/v1/probes/scan`) walks the bus on
the sensor task's next tick; what it found shows in `state.probes` and
in the log. No reboot is needed. While no probe table is configured the
controller also re-walks the bus by itself every 60 s, so a probe
plugged in later appears on its own.

## Controller input voltage

The controller is fed 12 V over the link ribbon from the first plane
core on its link. `vin_trim`
(default 1.0) multiplies the measured input voltage to calibrate out
resistor tolerance: compare `vin_v` in the state payload with a meter
and set the ratio.

`vin_min_mv` and `vin_max_mv` (10000 and 14000 by default) are the
window the input is expected to stay in. Outside it the `vin` fault bit
is set (Modbus input register 13, bit 3); either bound at `0` switches
that side of the check off, and `vin_max_mv` cannot exceed 36000. The
window only reports: acting on a sagging supply is a rule's job.

## Host detection

`host_detect_w` (default 3.0 W, range 0 to 50) is the slot power at or
above which a dark host LED is reported as `host: off` rather than
`host: unknown`. The opto that reads the LED cannot tell an unconnected
front-panel cable from a dark LED, so the slot's power meter supplies
the missing evidence: a module with nothing behind it idles at about
2 W on its 48 V input, and a node that is only switched off draws more.
Set it to `0` to let the LED decide alone, as the controller did before
the setting existed. It is a whole-section setting, not per node, and a
save applies it at once - the host states are derived again without a
reboot. A lit or blinking LED is proof of a node whatever the slot
draws.

## Is it still running

`host_running_w` (default 15.0 W, range 0 to 250) is the other side of
the same measurement, and the one `off` acts on: with the rail up and
the LED dark, a slot that keeps drawing more than this for two seconds
holds a host that is still running - behind a front panel the plane
cannot see - and `off` cuts the rail. Below it the LED is trusted and
the standby rail stays up.

Set it above a host's standby draw plus the module's own idle loss
(about 2 W for a PM-19V-250W-B) and below the lightest running host.
`host_detect_w` is far too low for this: a host in standby with a BMC
alive draws 5 to 15 W. Measure a node both ways on the bench if the
frame is mixed - `w` in `state` while the host runs, and again a minute
after it has shut down - and put the threshold between the two. `0`
turns the check off, and so do the escalations `none` and `hold`, which
asked for no cut at all.

Like `host_detect_w` it is whole-section, not per node, and a save
applies to the next command.
