# Recovery

Which path applies depends on what you still have. The first half of
this chapter is the controller: everything there works over the
network, and the USB console is the extra option for a controller on
the bench. The second half is the planes: what to do when one stops
answering or latches something off, and how to bring back a plane core
on the bench.

## Lost the admin password

With the recovery token or the fleet key, factory-reset the controller
over the network (below), then set a new password. The configuration
is lost; import the export you kept.

With USB access: `set-password <new>` on the console. The
configuration and the existing API tokens stay (the device salt is
kept, not re-minted).

## Lost the network configuration

Wait for the safety nets first:

- A staged change that was never confirmed reverts by itself after the
  confirm window (default 5 min). A `net` change reverts with a reboot;
  `mqtt` and `sec` revert in place, within about 5 s of the window
  passing.
- A static address whose gateway has not answered a ping, **and** which
  has accepted no connection, for the dead-man interval (default 1 h)
  is replaced by a DHCP address. Look for the MAC in the DHCP leases.
  With an empty gateway the dead-man cannot probe and stays disarmed;
  the boot log says so.

If the controller is still unreachable at any address, a factory reset
over `POST /recover` puts it back on DHCP with no password. That
endpoint answers on HTTPS at whatever address the controller has,
including a 169.254.x.x link-local one.

None of this touches the planes: they keep every node as it is while
the controller reboots or is unreachable.

## Factory reset over the network

Two credentials are accepted; either resets the controller. The call is
rate-limited to one attempt per minute and logged as a security event.

**With the per-device recovery token:**

```sh
curl -sk -X POST -d '{"token":"XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX"}' https://<addr>/recover
# -> {"v":1,"id":"api-7f3a91c2-7","ok":true,"result":"accepted","error":null}
```

**With the fleet recovery key**, from the workstation that holds the
private key:

```sh
cd firmware
cargo run -p granite-sim -- recover <addr>
```

The tool fetches a fresh nonce from `/id`, signs
`device || nonce || "factory-reset"` with the key and posts the
signature; nonces expire after 5 minutes and are single use. The
device certificate is not trusted here on purpose (it is self-signed);
the signature is the authentication.

After either call the controller erases its configuration and secrets,
keeps the `factory` namespace (recovery token, fleet key, device key
and certificate), and reboots into first-setup mode on DHCP. The
recovery token stays the same, so your record stays valid, and the
first setup after a reset shows it again. The HTTPS certificate and
its fingerprint also stay the same, so anything pinning it keeps
working. Reconnect, set a password, import the configuration export,
re-enter the MQTT password, recreate API tokens.

The node settings (names, boot policies) are part of the configuration
and go with it; the planes keep their nodes as they are.

## Factory reset with the password

Maintenance page, type the device id to confirm, or:

```sh
curl -sk -H "Authorization: Bearer $T" -X POST -d '{"confirm":"granite-37adc7"}' https://granite-37adc7.local/api/v1/factory-reset
```

Same result as above. On the console: `factory-reset CONFIRM`.

## A controller that does not boot

If an OTA image is bad, the bootloader already handles it: an image
that cannot validate rolls back to the previous slot, which is never
the slot the update wrote and therefore still holds the last image that
validated. There is no `factory` partition behind that (its space went
to the two OTA slots), so if both slots are invalid the controller
needs USB, which means lifting it out. Two bad updates in a row cannot
cause this - only losing the good slot as well, for instance to flash
corruption.

## Replacing a controller

1. Export the old controller's configuration if it is still reachable.
2. Flash and commission the new one on the bench with the
   `link-canfd` image (MAC, token, password, fleet key).
3. Import the export; the device id and topic base change with the
   MAC unless you override `sys.device_id`, so update the broker ACLs,
   the MQTT subscribers and the Modbus master.
4. Move the link ribbon (J15), the probe and dry-contact cables and
   the Ethernet cable, check that every plane is found again, seal.
   The new controller is powered from the link as soon as the ribbon
   is on.

The node ids come from the plane address straps and the slot, not from
the controller, so they do not change with the controller.

## What the controller logs

Every security event (login, lockout, password set, token created,
fleet key set, recovery accepted or rejected) goes to the log ring,
to the MQTT `event` topic when connected, and to the `log` topic at
or above the configured level.

## After a crash

A controller that crashes reboots by itself and carries on, so the
first question is whether it happened at all. The board keeps a **crash
record** across reboots and shows it everywhere it can, so nobody has
to have been watching at the time:

- the setup page: a red banner on the Status page while a restart is
  unacknowledged, and the whole record on the Firmware page;
- `GET /api/v1/crash`, and the same block as `crash` inside
  `GET /api/v1/status`;
- the retained MQTT topic `<base>/crash`, republished on every broker
  session, plus one `sys` event (`coredump` when a dump was written,
  `crash` when there is none);
- Modbus input registers 17 (unacknowledged), 18 (total) and 19 (the
  reason), and fault bit 10 while anything is unacknowledged;
- the console: `crash`.

What the record says:

| Field | Reads |
|---|---|
| `reason` | `panic`, `task_watchdog`, `int_watchdog`, `brown_out` or `unknown`. A reboot, an OTA, a factory reset, the reset pin or opening the USB console port is planned and writes nothing. |
| `panic` | The panic message and the line it came from, for a panic. This is the field that names the bug, and it used to reach the USB console only. |
| `task`, `pc`, `ra`, `cause`, `mtval` | From the coredump, when one was written. |
| `fw`, `image_sha` | The version and image hash that crashed - after an OTA, not the one now running. |
| `uptime_s` | How long it had been up. `null` when the board lost power (the record lives in RTC memory until the next boot writes it to flash). |
| `boot_unix` | When it came back, once the clock has synced. `null` when NTP never did. |
| `count`, `unacked` | How often this has happened, and how much of that nobody has seen. A board that crashes every few hours is told from one that crashed once by watching `count` climb. |

A brown-out is the useful negative: a record with no dump and no panic
message is power, not software.

Acknowledge it once you have the detail - that is what drops the
banner, `unacked` on the retained `crash` topic and fault bit 10, and it
keeps the history:

```sh
curl -sk -H "Authorization: Bearer $T" -X POST -d '{}' \
  https://granite-37adc7.local/api/v1/crash/ack
# and, once the counter has served its purpose:
curl -sk -H "Authorization: Bearer $T" -X POST -d '{"clear":true}' \
  https://granite-37adc7.local/api/v1/crash/ack
```

`{"clear":true}` zeroes `count` and drops the record itself; a plain
acknowledgement keeps both. Either way the acknowledgement is in the
security log. A factory reset does **not** clear the record - how often
a board has crashed belongs to the board, not to its configuration - so
clear it deliberately when a controller changes hands.

### Reading the coredump

A panic or a watchdog reset also writes a coredump into the `coredump`
partition before the board restarts, and `sys.coredump_report` (on by
default) is what publishes the `sys` event about it on the first broker
session. Reason, task, program counter, return address, cause and image
hash are in the record and in that event, which is usually enough to
say what died.

For a backtrace, fetch the dump itself - no USB, no lifting the
controller out:

```sh
curl -sk -H "Authorization: Bearer $T" \
  https://granite-37adc7.local/api/v1/coredump -o coredump.elf
espcoredump.py info_corefile --core coredump.elf --core-format elf \
  firmware/granite-fw/target/riscv32imac-esp-espidf/release/granite-fw
```

The image hash in the record (`last.image_sha`) is what tells you which
build to point `espcoredump.py` at; it is the `key_id` of
`GET /api/v1/firmware` of that image. The dump stays in flash until the
next crash overwrites it, so it can be fetched long after the reboot,
and `GET /api/v1/coredump` answers 404 when there is none - while
`last.dump` in the record says whether to expect one.

Not every unplanned restart writes a dump: a hang that ends in a
watchdog may not get that far. The controller remembers which dump it
has already seen, so such a record says `"dump": false` and carries no
task or pc rather than borrowing those of an older crash. The older dump
is still in flash and still downloadable, but it is not this crash's.

## A plane that does not answer

The controller asks every plane for its status once a second. A plane
that misses two transactions in a row is declared lost:

- an event `"kind":"plane","what":"plane_lost"` with its address,
- its bit drops out of the plane bitmap (input register 15), and fault
  bit 0 ("a plane stopped answering") goes up and stays up until that
  address answers again; fault bit 7 is set when no plane answers at
  all. The controller board's own LED does not show either; only a
  development board built with the `rgb-led` feature turns its colour
  LED red at 2 Hz for them (see [Status LED](led.md)),
- its nodes drop out of the state payload, jobs that were running on
  it fail with `link_lost`, and new commands to its nodes are refused
  as absent.

The plane itself carries on: it runs its slots without a controller
and keeps every node as it was. Nothing is switched because the link
went away.

The controller looks for the address again every 10 s. When the plane
answers, `plane_found` follows and its nodes come back. Things to
check in between: the link ribbons (controller to core J2, core J3 to
unit 1) and the unit-to-unit joints, the termination caps on the last
unit, the plane's own power, and the address switch on the core. The
`link` console command shows the CAN error counters and bus-off count;
a link that goes bus-off recovers by itself and is counted. When the controller reports
`address_collision`, two planes are set to the same address; only
fixing the switches helps.

## A plane that rebooted

`plane_rebooted` says the plane came back with a new boot count. After
a commanded reboot, a watchdog reset or any reset that kept its supply,
the plane takes over its intended state from its backup registers and
the unit expanders held their outputs through the reset: nodes do not
move.

After a loss of the core's own power the backup registers are gone.
The hardware default then applies: every slot ON. The plane flags
"intended state lost" (`intended_state_lost` in the plane's state),
and the controller re-applies `power_off` to every node it last
commanded rail-off, which shows up as `intended_off_reapplied` with
the node list. The controller keeps that list in its configuration
store and writes it only when the list changes (a node switched off or
back on), not on a timer, so it costs no noticeable flash wear; it also
works when both rebooted. A node you turned on since is not
in the list and is left alone. The list also holds a node whose
`force_off` cut its rail but ended `failed` (controller and plane
firmware from master after 2026-11-29).

The re-apply runs on every slot report for as long as the plane flags
the loss, and the flag stays up until the plane is reset with its
supply kept (a `plane_reboot` clears it). It skips a node for half a
second after any job on it ends, so it does not answer a cut you (or it)
just commanded with another one: before 2026-11-29 a `power_off` on a
plane that flagged the loss was followed a second later by a second
`power_off` job of the controller's own, on a slot that was already off. If a node keeps going dark
some seconds after it comes up, look for `intended_off_reapplied` naming it, and
switch it on with `on`, `power_on`, `cycle` or `clear_latch`: any of
them takes it out of the list, whatever its outcome. See
[Controlling nodes](nodes.md#when-something-reboots).

A power loss is also a plane boot, so the boot policies run with it -
but not for the nodes on that list. A node with `boot_policy = on` that
you had switched off by hand stays off, and the log warns
`boot policy on skipped, node 58 intended off` (controller firmware
from master after 2026-11-29). Before that the policy won, which put
such a node back on a minute after the power came back *and* dropped it
from the list, so the next power loss did not even re-apply it. See
[Nodes that stay off](nodes.md#nodes-that-stay-off).

## Latches

A fault latch is never reset behind your back. Find the cause first,
then clear the latch by command. The plane's log (below) usually says
what tripped.

| Event | What happened | Clear with |
|---|---|---|
| `tripped` | The slot's trip latch cut the node (three causes, below). | `clear_latch` on the node, then `on`; or any cut of its rail (`power_off`, then `power_on`) |
| `power_limit_trip` | The slot's power limit tripped its latch. | `clear_latch` on the node |
| `retry_limit_reached` | The slot's hot-swap kept dropping out; the plane set the slot OFF. | `on` or `power_on` on the node |
| `unit_hot_swap_latched_off` | A unit board's input hot-swap faulted and the plane is holding it off; both of its nodes are dark. `latched_off` is set on the unit in the state payload. | `unit_reset` on the unit |

Over the API, with the node id or the unit as the target:

```sh
B=https://granite-37adc7.local
curl -sk -H "Authorization: Bearer $T" -X POST "$B/api/v1/nodes/5/clear_latch?wait=1"
curl -sk -H "Authorization: Bearer $T" -X POST "$B/api/v1/nodes/plane0.unit1/unit_reset?wait=1"
```

The same over MQTT:

```json
{"v":1,"id":"ur-1","action":"unit_reset","target":"plane0.unit1","args":{}}
```

Units are numbered 0-3 in the order of the chain: `plane0.unit0` is
the first unit board on plane 0.

### A tripped slot

`tripped` does not mean "overvoltage". One latch per slot cuts the rail
and three things set it, and the plane cannot tell the first and the
last apart:

- **A short or an overload on the node port.** The module lost its
  power-good while the slot was armed, and the slot cut. This is the
  common one: a shorted or miswired node cable, a motherboard that
  pulls far more than the module can give, or a module that died.
- **The slot's power limit.** The slot monitor's alert pulls the same
  line, so the node reports `power_limit` as well as `tripped` and the
  power figures say what it drew.
- **A real overvoltage.** The module's own kill output. It looks exactly
  like the first case to the plane, so nothing in the report tells them
  apart: the module's output voltage, measured at the port, does.

A healthy module does not overvolt; the kill output is there so that a
dying one does not take the motherboard with it. The ways it happens:

- **The converter fails.** The module steps 48 V down to 19 V. If its
  top switch fails short, or a resistor of its feedback divider opens
  (a cracked part is enough), the output climbs towards the 48 V input.
  The module's comparator pulls its kill output and the slot is cut in
  microseconds, before the host sees 48 V.
- **Something feeds the port from the other side.** A motherboard that
  is also powered from elsewhere - a second supply, a USB-C charger on
  the bench - can push a higher voltage back into the 19 V.
- **A load that drops away at once** makes any converter overshoot a
  little. A sound one stays well under the threshold; one that trips on
  it is already failing.

A slot that trips with no short, no overload and no `power_limit` in
sight is therefore a reason to measure that module's output at the
port, or to swap the module, before switching the node on again.

Recovery is the same for all three: find the cause, then `clear_latch`
on the node and `on`. A fault that is still there trips the slot again
within about 100 ms of the switch-on and is reported again. The
controller called this fault `ov_latched` until 2026-11-30, which read
as "overvoltage" and was misleading - the latch, the bit and the
command are unchanged.

The two latches behave differently:

- **The slot trip latch** is cleared by `clear_latch`, and
  also by the plane in three cases that are start-up artifacts of the
  module, not fault resets: once each time a unit board's input comes
  up, held for 100 ms across every switch-on of a slot that is not
  latched, and held for as long as a slot is switched off. So any cut
  of a latched slot's rail clears it, and the next switch-on comes up
  clear. A fault that is still there trips it again about 100 ms later
  and is reported again.
- **The unit hot-swap hold** is never cleared automatically. Only
  `unit_reset` or the plane losing power drops it.

A rail-on verb (`on`, `power_on`, `cycle`, `clear_latch`) on a slot
that ends latched reports `failed` with `slot latched: <latch>`, not
`done`.

A slot whose module ID reads open or unknown (`module_class`) is not
switched on, and a running slot whose ID goes open for about a second
is switched off: check the module's seating and its auxiliary contact
before anything else. This needs controller and plane firmware from
master after 2026-11-29.

A unit's input hot-swap restarts on its own after a fault, about once
every two seconds, for ever: the limiter has no latch of its own. The
plane is the latch. When it sees the unit's power-good drop for half a
second while the 48 V bus is good, it calls that a unit fault, holds
the unit off and raises `unit_hot_swap_latched_off`. A power-good that
drops because the *bus* sagged or spiked is not a fault and is not
held: the unit comes back by itself when the bus does.

`unit_reset` releases that hold. There is nothing to pulse, so sending
it to a unit that is running costs its two nodes nothing - but it is
still worth knowing why a unit latched before releasing it. The result
comes back about a second later: `done` if the unit carries power
again, `failed` if the fault is still there and the plane latched it
again.

The plane keeps the hold through its own resets. It drops it only when
the plane loses power: the unit then retries until the plane has booted
and seen the fault again. A unit whose plane is dead or unplugged from
the chain retries for ever and is never held off - by design, since
nothing in the fluid should depend on firmware to carry power.

## A node powered while it says off

A node whose `faults` carry `powered_while_off` has its rail up while
the plane holds it off: the slot's hot-swap has been reporting power
good for a second or more, so `power` reads `on` and not `off`. The
node is running on 48 V that no command asked for, which is why the
state says `on` - that is the thing to act on, not the intent. (The
second is a dwell: a rail still decaying in the poll after a cut is not
this, and nothing is published for it.)

The cause the bench found (2026-12-01) is a **unit expander that reset
or browned out while the plane was running**. Every control line of a
unit board comes off one expander, and at that part's defaults every
pin is an input: the slot's OFF line then falls to its pull-down, which
means the rail on, and the module's run line with it, which means the
host running. The plane's writes still go through - the part answers -
but they land in registers that drive nothing, so `power_off` reports
"rail cut" with 48 V on the slot.

What to do:

- **Plane firmware from 2026-12-01 or later** reads each unit's
  configuration registers back once a second and re-applies the
  intended state by itself. The fault clears within a second, and the
  plane raises `unit_reset_seen` on the unit and logs "unit reset
  seen". Nothing to do but read the log and find out why the expander
  reset: the chain cable's 3V3, a connector, a brown-out.
- **Older plane firmware** never looks, so the state stays wrong until
  the plane is restarted: `plane_reboot` on the plane. It comes back,
  finds the expander at its defaults and puts every slot where it
  belongs.
- **The fault stays with current firmware.** Then the expander is not
  at its defaults and re-applying changes nothing: an expander pin that
  will not drive, a shorted MOSFET gate, a broken trace. The plane logs
  "powered while off <slot>" once for it. The node carries power until
  the unit board is seen to: no command can cut that slot any more, so
  shut the host down from inside it and pull the unit's 48 V input when
  you can take both of its nodes down.

## Reading a plane's log

Each plane keeps its own log ring, the last eight lines of what it saw
and did: a latch, a hot-swap that dropped out, a sequence that failed,
its own boot. This is the place to look for why a unit or slot latched.

The controller reads the ring by itself after a plane reports trouble
(`tripped`, `unit_hot_swap_latched_off`, `retry_limit_reached`,
`power_limit_trip`, `sequence_failed`, `pgd_lost`, `plane_boot`,
`rolled_back`) and after a plane reboots, at most once per plane every
3 s. Each new line goes to the controller's log and so to the MQTT
`.../log` topic, with target `planeN` and the plane's own uptime in
front: `[plane <ms> ms] ...`. `sys.log_level` filters these like any
other log line.

To read it on demand, over MQTT:

```json
{"v":1,"id":"pl-1","action":"plane_log","target":"plane7"}
```

or over the API:

```sh
curl -sk -H "Authorization: Bearer $T" "$B/api/v1/planes/7/log"
# {"ok":true,"plane":7,"lines":[{"uptime_ms":..,"level":..,"text":".."}],"stale":false}
```

`level` is the plane's own: 1 error, 2 warning, 3 info, anything
higher debug. The reply is a fresh read of the ring. `"stale": true` means the plane
did not answer and the lines are the last ones the controller read. A
plane that is not present is a 404 over the API.

## Rebooting a plane

```sh
curl -sk -H "Authorization: Bearer $T" -X POST "$B/api/v1/nodes/plane0/plane_reboot?wait=1"
```

The plane core restarts and takes over its intended state from the
backup registers, as above; its nodes keep running. Use it when a plane
answers but misbehaves. Over Modbus the plane command word (holding
register `200 + plane`) carries `plane_reboot` and `unit_reset`.

## When the plane core is dead

No firmware is in the plane's safety chain. When the core is not
running at all:

- the unit expanders keep the outputs they last had, so an OFF slot
  stays OFF and a running node keeps running;
- a button press that was in progress ends within about 1 s, because
  the press enable on the units needs the core to keep retriggering
  it;
- a unit board that loses and regains its supply comes back with its
  expander at hardware defaults: every slot ON and its hot-swap ON,
  and a unit the plane was holding off after a fault starts retrying
  again until the plane is back and latches it;
- the overvoltage cut and the current limits are hardware and keep
  working.

So a dead core leaves the nodes powered, but nothing can switch them
until the core runs again.

## Bench recovery of a plane core

**Status:** the plane core application (`plane-fd`) runs on the
first cores and is flashed whole over SWD. Its bootloader `plane-boot`
is not written, so today SWD writes the application alone and the A/B
image swap below is the one ADR 0002 lays down for when the bootloader
exists. Cores with the STM32G070 (every core built so far) stay on SWD
for good; see [Firmware updates](firmware-updates.md#plane-firmware-updates).

A plane core is recovered out of the fluid, on the bench, over SWD.
The core board has two SWD connectors on the same lines (SWDIO,
SWCLK, NRST, 3V3 reference, GND):

- **J5**, Tag-Connect TC2030 pads, for a TC2030 cable without a
  header on the board;
- **J6**, a keyed ARM Cortex 10-pin 1.27 mm header, for the usual
  ribbon of an SWD probe.

Power the core board itself; do not count on the probe to power it.
SWD writes both images: `plane-boot`, which is only ever written over
SWD and never in the field, and `plane-fd`. Flash the `link-mcp` build
of `plane-fd` (the default; the first batch has the STM32G070 with an
MCP2518FD), with `probe-rs` or the `cargo run --release` runner in
`firmware/plane-fd`; wiring and steps in
[Flash a plane core over SWD](../commissioning/flash-core.md). The plane's address comes from the switch on the
core, not from the image, so a reflashed core keeps its address.

The STM32's own ROM bootloader is no way in over the link: the
STM32G070 has no CAN controller of its own, and the ROM bootloader
does not drive the MCP2518FD. It is a bench fallback at most, has no
rollback, and how to enter it on the core board is not documented;
use SWD.
