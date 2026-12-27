# Controlling nodes

Every interface, the HTTP API, MQTT, Modbus and the rules, sends the
same commands through the same dispatcher. The controller does not
press anything itself: it checks the target, hands the verb to the
plane that holds the node, and the plane runs the sequence (rail,
buttons, LED, timeouts, escalation) on its own. This page describes
what the verbs do and what the states mean; the exact message formats
are in the reference.

## Node state

A node has two state axes, the rail and the host, plus telemetry.

`power`, the slot's rail:

| State | Meaning |
|---|---|
| `off` | The rail is switched off: by a command, by the plane's retry limit, or by an escalated `off`. |
| `on` | The hot-swap reports power good; the slot carries the node. |
| `starting` | The rail is enabled and waiting for power good. |
| `fault` | The slot's trip latch is set, the power limit tripped, the retry limit was reached, or the unit board's input hot-swap faulted and the plane is holding it off. |
| `absent` | No module in the slot, or no unit board on that part of the chain. |
| `unknown` | The plane is not answering, or has not answered yet. |

`host`, the motherboard, read from its power LED:

| State | Meaning |
|---|---|
| `off` | The LED is dark **and** something says a node is there: the slot draws at least `host_detect_w`, or the LED has been lit since the rail came up. |
| `on` | The LED is steady. |
| `sleep` | The LED blinks: the host sleeps. |
| `unknown` | The rail is off, there is no reading, or the LED is dark with nothing to say a node is there at all. |

The opto that reads the power LED sees an unconnected front-panel cable
exactly like a dark LED, so a dark LED on its own cannot tell "the host
is off" from "there is no host". The slot's own power meter settles it:
a module with nothing behind it idles at about 2 W on its 48 V input,
and a node that is merely switched off draws more than that. The
threshold is the `nodes` setting `host_detect_w` (default 3.0 W, range
0 to 50 W); `0` means the LED decides alone, which is what the
controller did before the setting existed. A lit or blinking LED is
proof of a node whatever the slot draws, and that proof lasts until the
rail goes down, so a host that shuts itself down to a small standby
draw still reads `off` and not `unknown`.

A hung node is not a state: nothing can tell a frozen OS from a running
one. It is `on`, and its `last_job` tells you when it was last reset.

Each node also reports `v`, `a`, `w` (and `w_min` / `w_max` since the
plane last cleared them), `temp_c`, `energy_wh` (since the plane's
first boot), `module_class` (which module the plane read off the slot's
ID resistor: `5` is a PM-19V-250W, `0` none, `1` a shorted ID pin; the
reference has the whole table), `busy` while the plane runs a sequence
on the slot, and `faults`, a list of names:

| Fault | Meaning |
|---|---|
| `absent` | No module, or no unit board. |
| `tripped` | The slot's trip latch is set and has cut the rail. Three things set it: a short or an overload on the node port (the module lost power good - the common one), the slot's power limit (`power_limit` is set as well), or a real overvoltage from the module itself, which looks the same to the plane. It stays set until `clear_latch`, or until the slot is switched off (see below). Find the cause before you bring the node back. Called `ov_latched` until 2026-11-30. |
| `power_limit` | The slot exceeded the power limit in the plane's config. |
| `retry_limit` | The hot-swap dropped power good too often within the plane's window, and the plane switched the slot off. |
| `unit_latched_off` | The unit board's input hot-swap faulted and the plane is holding it off; the slots of that unit are down until `unit_reset`. |
| `powered_while_off` | The plane holds the slot off and its hot-swap has reported power good for a second or more: the rail is up under a node that should be cut, so `power` reads `on` and not `off`. The second is a dwell, so a rail that is still decaying just after a cut is not reported as this. A unit expander that reset mid-run is the usual cause; the recovery page has what to do. |
| `cross_check` | The LED and the rail disagree: the LED is lit with no current or with the rail off, or the LED wait of an `on` or `cycle` never saw it light. The last one is sticky until a later wait sees light, so an `on` sent to a slot with no host cabled leaves `cross_check` standing. Never shown for a node with `front_panel` false. |

The plane never resets a real fault behind the operator's back, but
it does keep the slot trip latch from setting on the module's
own start-up. The module's overvoltage comparator runs under-supplied
for a few milliseconds each time the module gets its input, and for as
long as its slot is off, and can set the latch for nothing then. So the plane
clears the slot latch once when a unit board's input comes up, holds
it clear for 100 ms across every switch-on of a slot that is not
latched, and holds it clear for as long as a slot is switched off. The
consequence for an operator: a slot that tripped on a real fault
stays latched until `clear_latch` **or until its rail is cut** -
`power_off`, an `off` or `force_off` that cut, the retry limit, the
`on_all` stagger. `power_off` followed by `power_on` therefore also
clears `tripped`. A fault that is still there trips the slot again
about 100 ms after the switch-on, and the latch is reported every time
it sets (`tripped` event, the plane's log). The unit board's
hot-swap hold (`unit_latched_off`) is never cleared automatically: only
`unit_reset` or the plane losing power drops it.

**Module ID.** The plane reads each slot's module ID resistor
(`module_class`) and refuses to switch on a slot whose ID reads open or
is not one it knows; the command ends `failed`. A running slot whose ID
goes open (held for about a second, so a glitch does not count) is
switched off. A module whose auxiliary contact came loose therefore
cannot run without supervision. This needs controller and plane
firmware from master after 2026-11-29; older firmware does not check
the ID before a switch-on.

## Verbs

| Verb | Target | What happens | Typical duration |
|---|---|---|---|
| `on` | node, `all` | If the host LED is already steady: done, nothing changes. Otherwise rail on if it is off, wait up to 15 s for the LED, press PWR once if it stayed dark, and wait again. | up to about 30 s |
| `off` | node, `all` | If the host is already dark: done, and the rail stays up unless, with the default escalation, the slot still draws more than `host_running_w` (see below). Otherwise a short PWR press (the OS sees an ACPI power button and shuts down), then wait `t_soft_off_s` (default 120 s) for the LED to go dark, then **escalate** per the node's `escalation`. With the default escalation the controller then checks the slot's draw and cuts the rail if the host is still running behind a dark LED. | up to `t_soft_off_s` + 12 s |
| `force_off` | node, `all` | No short press: hold PWR 5 s at once (not with escalation `none` or `no_escalate`, which skip the hold), then cut the rail if it is still up, whatever the LED said. Always ends with the rail down. The verb the leak and over-temperature rules use. | about 10 s |
| `force_button_off` | node, `all` | The hold alone: PWR for 5 s, and the rail is left alone whatever the LED says. Refused on a node with no front panel. | about 6 s |
| `force_power_off` | node, `all` | The rail alone, now: no button, no shutdown. The same thing `power_off` does, reported as the hard cut it is. | under a second |
| `reset` | node, `all` | A 300 ms press on RST. | 0.3 s |
| `cycle` | node, `all` | Rail off, wait 5 s, rail on, then a PWR press if the host stays dark after the LED wait. | about 5 s + up to 15 s |
| `press` | node, `all` | Raw press of PWR (default) or RST, 50..10000 ms (default 300). Ignores the LED. For motherboards that need something unusual. | as given |
| `on_all` | all | Staggered start of the present nodes that are off, see below. | 2 s per slot, then the `on` waits |
| `power_on` | node, `all` | The rail only: enable the slot. No button. | under a second |
| `power_off` | node, `all` | The rail only: disable the slot. No button; the host loses power at once. | under a second |
| `clear_latch` | node, `all` | Clear the slot's trip latch. | under a second |
| `unit_reset` | `planeN.unitU` | Let the plane's hold on a unit board's input hot-swap go after it latched off. No pulse, so a running unit keeps its nodes. Never done by `on`. | about a second |
| `plane_reboot` | `planeN` | Reboot the plane. The slots keep their state: the plane saves it first and restores it on the way up. | a few seconds |

`on` on a slot with nothing cabled behind it, or on a node that
powers itself on from the BIOS, waits for an LED that never lights,
presses PWR, waits again and ends `failed: no_host_light` after about
30 s with a sticky `cross_check`. The rail is up all the same. For such
a slot use `power_on`, or set the node's `front_panel` to false so that
`on` is the rail.

`off` and `power_off` are different on purpose. `off` means "shut the
host down" and leaves the standby rail up when the host obeyed; only
`power_off` (or a cut) takes the rail down.

The escalation of `off` comes from the node's setting (see
[Nodes and boot policy](../commissioning/nodes.md)): `none` stops and
fails, `hold` holds PWR for 5 s and leaves the rail, and the default
`hold_then_cut` also cuts the rail if the LED is still on after the
hold.

### Why the controller cuts rails the plane did not

The plane decides whether to cut from the host's power LED, and the
opto reads a front-panel cable that fell out exactly like a dark LED.
A `force_off` that trusted the plane therefore reported "done" while
the host kept running - seen on the bench, and `force_off` on `all` is
what the leak and over-temperature rules do. So the controller finishes
the job itself:

- **`force_off`** cuts the rail whenever the slot still reports it
  enabled, whatever the plane's sequence answered. It always ends with
  the rail down. A host that did shut down loses its standby power too
  (BMC, wake-on-LAN): that is the price of an emergency verb that
  cannot be fooled by the cabling. `force_button_off` is the hold with
  no cut, for when that matters.
- **`off`** keeps the rail unless the slot is still drawing: with the
  LED dark and the rail up, a draw above `host_running_w` (default
  15.0 W, range 0 to 250) held for two seconds means the host is still
  running, and the rail is cut. Below it the LED is trusted and the
  standby rail stays up. Escalation `none` and `hold`, and a threshold
  of `0`, never cut.

A job that had to cut says so: `rail_cut` in the ack, in the HTTP job
result and in the `action_done` event. It is not the same as
`hard_cut`, which means no shutdown was tried at all
(`force_power_off`, and the verbs of a node with no front panel).

Whether a front-panel cable is really plugged in cannot be detected,
which is why `force_off` does not depend on the LED. The per-node
`front_panel` setting is what an operator configured, and a UI uses it
to leave out the verbs that would press nothing.

### `on_all`

`on_all` is a staggered `on` over the nodes that are **not running**.
It ignores the target it was sent with and takes every present node
whose host is dark (a host that is on, or asleep with a blinking LED,
is left alone entirely). It then runs in two stages: first each plane
switches the slots **whose rail is down** off and brings them back one
at a time, 2 s apart, so the inrush of eight boards does not land at
once; then every node of the set gets an `on`, which presses PWR on the
hosts that stayed dark.

A node that is already powered is never named to the stagger, so it
keeps its rail and only gets its press: there is no inrush to spread
for a slot that already carries a board. Nothing that runs is cut, so
`on_all` is both "bring up a dead frame" and "make sure everything is
on". When every present node is already running it is answered with
`done` and no plane job at all.

### Arguments

| Arg | Used by | Meaning |
|---|---|---|
| `no_escalate` | `off`, `force_off` | Escalation `none` for this command only. On `off` that means no hold and no cut at all, the `host_running_w` cut included: the verb fails if the host stays lit. On `force_off` it removes only the hold: the controller still cuts, and `force_off` still ends with the rail down. |
| `hard` | `on`, `cycle`, `on_all` | Do not wait for the host LED: the plane presses PWR after its minimum settle time. |
| `switch` | `press` | `pwr` (default) or `rst`. |
| `duration_ms` | `press` | 50..10000, clamped to that range. Default 300. |
| `force` | any | Accepted for older clients and carried, but it overrides nothing: the plane decides whether a node is there. |

## Targets

| Target | Spelling | Used by |
|---|---|---|
| One node | `1`..`64` | every node verb |
| Every present node | `all` | every node verb |
| One plane | `plane0`..`plane7` | `plane_reboot` |
| One unit board | `plane0.unit0`..`plane7.unit3` | `unit_reset` |

A node verb on `all` is **one job per present node**, each with that
node's own settings and running on its own slot, exactly as if you had
sent the verb to each node in turn. It is accepted once (with the first
job id of the group) and acked once, when the last of those jobs has
reported; a group whose jobs did not all reach their goal is acked with
`<n> of <m> failed: <outcome>`, and each node's own result is in its
`last_job`. `all` with no present node at all is refused with
`no node is present`.

A node verb sent to a `planeN` or `planeN.unitU` target is refused with
`<verb> needs a single node target`.

## Commands complete later

A command is checked and **accepted**, and the reply carries the plane
job it became:

```json
{"v":1,"id":"api-7f3a91c2-9","ok":true,"result":"accepted","error":null,"job":12}
```

The plane reports the outcome some time later. It then shows up as an
`action_done` or `action_failed` event, as the node's `last_job` in the
state payload, as the MQTT ack and as the HTTP result of `?wait=1`,
both of which carry the same `job` number as the acceptance:

| Outcome | Meaning |
|---|---|
| `done` | The plane did what was asked. |
| `failed: <code>` | The plane refused it or the sequence did not reach its goal. |
| `absent: <code>` | The node, unit or plane was not there when the plane looked. |
| `link_lost` | The plane stopped answering before it reported a result. |
| `timed_out` | The plane answered but never finished, after the longest its sequence could take with this node's settings plus a minute of margin. |

A verb that should leave the rail carrying (`on`, `power_on`, `cycle`,
`clear_latch`) is not `done` while the slot is latched. If the slot
ends latched the outcome is `failed` with the text
`slot latched: tripped`, `slot latched: power_limit_tripped` or
`slot latched: unit_latched_off`, naming the latch to clear.

The `<code>` is the plane's result code: `busy`, `bad_argument`,
`conflict` (a sequence is already running on that slot, for example an
`off` still waiting for the host), `not_present`, `refused` or `failed`.
A verb sent to a node with a sequence running is not queued behind it;
it fails with `failed: conflict`. That goes for an `off` during a
`cycle` or an `on_all` too, while the rail is down: the sequence is
about to bring it back. Wait for `busy` to clear, or for the running
job's outcome.

One code is the controller's own. `failed: no_host_light` ends an `on`
or a `cycle` whose rail came up and whose PWR was pressed, and whose
host never lit its power LED. No board in the slot, no front-panel
cable, or a host that does not start.

### Refused at once

A command the controller can already tell is pointless is refused
before anything is written to a plane, with `ok: false` and a reason:

| Reason | Why |
|---|---|
| `node N is on plane P which is not present` | That plane does not answer. |
| `node N is not present` | The plane answers, but the slot holds no module. |
| `unit U of plane P is not present` | `unit_reset` on a unit board that is not on the chain. |
| `plane P is not present` | `plane_reboot` or `unit_reset` on a plane that does not answer. |
| `<verb> needs a single node target` | A plane or unit target with a node verb. |
| `this action needs a plane target`, `this action needs a unit target` | `plane_reboot` or `unit_reset` with the wrong target. |
| `no node is present` | `on_all`, or a node verb on `all`, with no present node to act on. |
| `node N has no front panel, so <verb> reaches nothing` | `reset`, `press` or `force_button_off` on a node with `front_panel` false. On `all` such nodes are left out of the group, and the command is refused only if no node has a front panel. |
| `plane_log needs a planeN target` | `plane_log` sent to a node or unit. |

A node on a plane that answers but has not reported its slots yet is
let through; the plane has the last word on presence.

Over HTTP a refusal is a 400 with the reason in `error`. Over MQTT it is
an ack with `ok: false`, published at once. Over Modbus holding
register 9 reads 3 (refused) or 5 (absent).

## When something reboots

**The controller reboots** (power cut, crash, update, `reboot`). The
planes keep their state and finish any sequence they are running; no
rail and no button changes. The controller rediscovers the planes and
reads their state. It sends **no** command of its own because of its
own restart: the boot policies belong to a plane boot, not to this one
([Nodes and boot policy](../commissioning/nodes.md)). What can still
act is an enabled rule, and the OFF re-apply below if a plane reports a
power loss. Jobs that were pending when it went down are not reported:
their outcome is in the node's state, not in an ack.

**A plane reboots** (watchdog, `plane_reboot`, a firmware update). The
plane restores every slot it had switched off from its backup
registers, so an OFF slot never comes on. The controller sees the boot
count change, raises a `plane_rebooted` event and shows the nodes the
plane reports. The boot policies of **that plane's** nodes run three
seconds later: `leave` by default, so by default nothing moves.

**A plane loses power.** Its backup registers are gone, the hardware
defaults bring every slot up, and the plane flags `intended_state_lost`.
The controller keeps the set of nodes it last commanded rail-off (in
flash, so this also works when both rebooted): every node switched off
with `power_off` or `force_power_off`, by `off` on a node with no front
panel, or by an `off` / `force_off` that ended with the rail cut. A
`force_off` that cut the rail is remembered even when the verb itself
ended `failed` (this needs controller and plane firmware from master
after 2026-11-29). While the flag is up, each of those nodes whose slot
reports itself enabled again is commanded off, on every slot report,
and an `intended_off_reapplied` event lists them. The flag stays up
until the plane is reset with its supply kept (`plane_reboot` will do),
so the re-apply keeps going until then. A node is taken out of that
set by any verb that wants its rail up (`on`, `on_all`, `power_on`,
`cycle`, `clear_latch`), whatever that verb's outcome - an `on` that
failed for want of a host still counts - so the controller never
fights an operator who powered a node on. If a node keeps losing its
rail some seconds after you switch it on, look for
`intended_off_reapplied` in the events; any of those verbs takes it
out of the set for good. That works for a node whose plane is not
there too (a plane moved to another address): `on`, `power_on`,
`cycle` or `clear_latch` on it answers `cleared` and takes it out,
where any other verb is refused (controller firmware from master
after 2026-11-29). A power loss is also a plane boot, so the boot
policies of that plane's nodes run as well - that is how a frame comes
back by itself after the site power returns, even when the controller
lost its own power with it - but they run **only** for the nodes that
are not in this set: see below.

**A unit board loses its 3V3** (chain joint). Its slots come up on
the hardware default while it is gone; when it is back the plane
configures it again and puts OFF slots back OFF, with a
`unit_reset_seen` event. A unit the plane was holding off after a
fault is held off again as soon as it answers.

**A unit board's input hot-swap faults** (a short on its 48 V, an
overload). The limiter restarts by itself about once every two seconds
and would do so for ever; the plane holds the unit off after half a
second of it and raises `unit_hot_swap_latched_off`. A power-good that
drops because the bus itself sagged or spiked is not a fault: nothing
is held and the unit comes back with the bus. See
[Recovery](recovery.md).

**The controller goes away** (unplugged, link ribbon cut). The planes
do nothing: every node stays as it is. The controller cannot act on a
node without its plane.

### Nodes that stay off

A node you switched off by hand stays off. The set described above is
the controller's memory of that. It lives in the configuration store,
written only when the set changes, and it beats
everything that would bring the rail back on its own:

- after a plane power loss the OFF is re-applied, so a slot the
  hardware defaulted on goes back down;
- the **boot policies do not run** for those nodes - `boot_policy = on`
  does not undo your `power_off`, and `off` is skipped too because the
  re-apply is already holding that rail down. The log says
  `boot policy on skipped, node 58 intended off` (a warning), once per plane boot
  (controller firmware from master after 2026-11-29).

Any verb that asks for the rail - `on`, `on_all`, `power_on`, `cycle`,
`clear_latch` - takes the node out of the memory, whatever that verb's
outcome. So "make this node behave normally again" is one `on`.

## Safety properties

- One sequence per slot at a time; a second verb on a busy slot fails
  with `conflict` instead of interleaving presses.
- Presses are timed by the plane and released again at every plane
  boot. A plane that crashes mid-press holds the button for well under
  a second, far short of the 4 s a motherboard needs for a forced off.
- A controller reboot, crash or update never presses anything and
  never moves a rail: no boot policy runs for it. What can move a node
  on its own is a plane boot (through the boot policies) and a rule you
  enabled.
- A real fault is never reset behind the operator's back. The slot
  trip latch is cleared only by `clear_latch` or by cutting the
  slot's rail, plus the start-up clears described under
  [Node state](#node-state); the plane's hold on a faulted unit is
  never cleared automatically. The hold survives a plane reset and is
  dropped only by `unit_reset` or by the plane losing power - a unit
  with no plane behind it carries power, which is how the hardware is
  built.
- A slot whose module ID reads open or unknown is not switched on, and
  is switched off if its ID goes open while it runs (firmware from
  master after 2026-11-29).

## From scripts

```sh
B=https://granite-37adc7.local; T=<api token>
curl -sk -H "Authorization: Bearer $T" -X POST $B/api/v1/nodes/3/on
curl -sk -H "Authorization: Bearer $T" -X POST -d '{"hard":true}' $B/api/v1/nodes/3/cycle
curl -sk -H "Authorization: Bearer $T" -X POST -d '{"switch":"rst","duration_ms":1500}' $B/api/v1/nodes/5/press
curl -sk -H "Authorization: Bearer $T" -X POST $B/api/v1/nodes/12/power_off
curl -sk -H "Authorization: Bearer $T" -X POST $B/api/v1/nodes/plane1.unit0/unit_reset
curl -sk -H "Authorization: Bearer $T" -X POST $B/api/v1/nodes/plane1/plane_reboot
curl -sk -H "Authorization: Bearer $T" $B/api/v1/state
```

The HTTP call returns as soon as the job is accepted, with
`"result":"accepted"` and the `job` number (or a refusal as a 400).
Watch the outcome in `GET /api/v1/state` (`nodes[i].last_job`), in the
MQTT `event` stream, or in the MQTT ack, which is published on
completion.

A script that wants the outcome in the reply adds `?wait=1`:

```sh
curl -sk -H "Authorization: Bearer $T" -X POST "$B/api/v1/nodes/9/clear_latch?wait=1"
# {"v":1,"id":"api-7f3a91c2-11","ok":true,"result":"done","error":null,"job":3}
curl -sk -H "Authorization: Bearer $T" -X POST "$B/api/v1/nodes/10/on?wait=1"
# 400: {"v":1,"id":"api-7f3a91c2-14","ok":false,"result":null,"error":"failed: conflict","job":7}
```

The wait is capped at 30 seconds; past that the reply is `accepted`
again and the job carries on. The controller has one HTTP server task,
so while a request waits nothing else is answered - the setup page
included. Keep `?wait=1` for scripts, one at a time, and keep reading
`last_job` for anything slower than the cap (a soft `off` with a long
`t_soft_off_s`).
