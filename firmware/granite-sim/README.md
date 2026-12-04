# granite-sim

The Granite controller, on the host. It runs the real `granite-core` -
the plane client, the job log, the rule engine, the dispatcher and the
HTTP route table - against fake hardware described by a scenario file,
and serves the real setup page (`firmware/web/`) over HTTPS with a
self-signed certificate. The browser experience and the API contract are
therefore the same ones the firmware serves, without a board.

## Commands

Run from `firmware/`, so the paths below are the ones that work:

```
cargo run -p granite-sim -- serve [--port 8443] [--bind 127.0.0.1]
                  [--scenario granite-sim/scenarios/two-planes.toml]
                  [--no-tls] [--assets web]
                  [--link i2c|can] [--drop-every N]
cargo run -p granite-sim -- recover [--key ~/.config/granite/fleet-recovery.key]
                  [--port N] [--no-tls] <host>
cargo run -p granite-sim -- keygen [--key ~/.config/granite/fleet-recovery.key]
cargo run -p granite-sim -- modbus-map > docs/modbus_map.md
```

- `serve` prints the device id, MAC, certificate fingerprint, the
  recovery token, the planes on the link with their unit count, the
  transport and the scenario file, then listens. The certificate is
  generated per run, so the browser warns once. `--assets <dir>` serves
  the page from disk so edits need no rebuild: the path is relative to
  the working directory, so it is `web` from `firmware/` and `../web`
  from `firmware/granite-sim/`. Without it the simulator serves the
  copies of `firmware/web/` compiled into it (uncompressed: the
  gzipped `dist/` is the firmware's business).
- `recover` is the fleet recovery tool from ADR 0001 component 13: it
  fetches `/id`, signs `device || nonce || "factory-reset"` with the
  fleet ECDSA P-256 private key and posts `/recover`. TLS is not trusted
  here (the device certificate is self-signed by design); the signature
  is the authentication.
- `keygen` writes the private key with mode 0600 and prints the public
  PEM for the Security page. It refuses to overwrite an existing key.
- `modbus-map` regenerates `firmware/docs/modbus_map.md` from
  `granite_core::modbus_map::render_markdown`.

## First setup with curl

```
B=https://127.0.0.1:8443
curl -sk $B/id
curl -sk -X POST -d '{"password":"correct horse battery"}' $B/api/v1/security/password
curl -sk -c jar -X POST -d '{"password":"correct horse battery"}' $B/api/v1/session
curl -sk -b jar $B/api/v1/status
curl -sk -b jar -X POST -d '{}' $B/api/v1/nodes/3/on
```

The node verbs answer `accepted` with a job number and the plane reports
the outcome later; `?wait=1` waits for it. `GET /api/v1/status` carries
the whole snapshot under `state` (`state.nodes`, `state.planes`,
`state.probes`), which is where a node's `power` and `host` axes are.

## Scenario file

Everything is optional, and a key that is left out takes the default of
`granite-sim/src/scenario.rs`: device `granite-510000`, MAC
`02:00:00:51:00:00`, firmware `sim-<crate version>`, 12 V in (the planes
feed the controller on rev D), the board at 32 C, one probe at 40 C, and
one plane at 0x30 with its four unit boards and a module in every slot -
nodes 1 to 8, their rails up the way a plane boots them, every host off.

There is no node section: a node is a slot on a plane (controller
ADR 0004 decision 2), so what a scenario describes is the board's own
sensors and the planes.

```toml
device_id = "granite-510000"
mac = "02:00:00:51:00:00"
fw = "sim-0.1.0"
recovery_token = ""        # empty: a generated one
boot = ""                  # empty: a random boot id per run

[hardware]
vin_mv = 12000
board_temp_c = 32.5
dry_in = [false, false, false, false]
link_up = true
vin_ramp_mv_per_min = 0    # drift, so the low-voltage rule can fire

[[probes]]
rom = "28ff000000000001"
name = "inlet"
temp_c = 40.0
ramp_c_per_min = 0.0
```

`boot` fixes this run's boot id (firmware ADR 0009 component 4), the
eight hex digits `GET /id` publishes and every command id the simulator
makes carries (`api-<boot>-<n>`). Empty is a fresh random one per run
and per simulated restart, which is what a board does; a fixed value
makes a whole payload comparable between runs.

A `[crash]` section is the crash record the controller boots with
(ADR 0007): on the host there is nothing to crash, so the scenario
states what the board would have read out of RTC memory and the coredump
partition, and the status banner, `GET /api/v1/crash`, the retained
`.../crash` payload and the registers can be checked against it.
`reason` is `panic`, `task_watchdog`, `int_watchdog`, `brown_out` or
`unknown`; leaving the section out is a controller with no record, which
is the normal case. `scenarios/crashed.toml` is a worked example.

Scenario keys that no longer exist are ignored without a word, because
the loader fills missing fields from the defaults and does not reject
unknown ones, so check a scenario against this README rather than
trusting that it loaded. `scenarios/hot-and-hung.toml` has a probe
climbing 2 C a minute, VIN falling and, on a plane at 0x30, a hung host
(`ignores_hold`) and one that ignores the short press. A host whose LED
wire is broken (running, reading dark) cannot be modelled: the LED
follows the host state.

## Planes

A `[[plane]]` section puts a simulated plane on the link
(controller ADR 0004 architecture item 3). Each one is a real
`plane-logic` `Plane` over plane-logic's own fake devices, and the fake
link in front of them (`src/planes.rs`) implements
`granite_core::hal::PlaneLink`: it hands the request bytes to
`Plane::handle_frame` and gives the answer back. Framing, CRC and
records stay in `granite-proto`; an address with no plane NAKs, and on
the I2C link `event_nodes()` answers 0xFF while any plane's
`event_pending()` holds, because EXP_INT is their wired OR and cannot
say which plane pulled it (ADR 0005 decision 6).

Every plane runs at its own 20 Hz (`plane_logic::model::POLL_PERIOD_MS`,
50 ms) from the simulator's main loop, so a sequence finishes and an
event shows up on EXP_INT with nobody polling.
`scenarios/two-planes.toml` is a full frame on the plane at 0x30 (four
unit boards, eight slots, one of them empty, one sleeping host, one that
ignores its PWR button) plus a single-unit plane at 0x31, with faults
arriving from 20 s in.

```toml
[[plane]]
address = 0x30
units = [0, 1, 2, 3]
blink_window_ms = [100, 500]   # shortens every wait on a host LED
monitor = "ina238"             # ina238 | ina228 (the FD batch 2 units)

[[plane.slot]]
slot = 0
module = true
module_id = 2815             # the 22k ID entry: a PM-19V-250W
load_ma = 1200
host_on = true
respond = "normal"             # normal | ignores_short_press | ignores_hold
blink_period_ms = 0            # non-zero is a sleeping host

[[plane.fault]]
at_s = 45
kind = "unit_unplug"
unit = 1
```

Fault kinds, with `slot` / `unit` / `count` / `value` / `on` as each one
needs: `drop_transactions` (NAK the next `count`), `corrupt_answer`
(flip a byte, so the controller's CRC check rejects it), `watchdog` and
`power_loss` (a plane reboot that keeps or loses the intended state),
`unit_unplug` / `unit_replug` (the chain cable), `expander_reset` (the
unit's expander resets or browns out mid-run with its 3V3 untouched: it
keeps answering with every pin an input, so the unit's slots come back
on under a plane that believes them off - the PP-48 bench of
2026-12-01), `unit_hot_swap_latch`
(an overload on the unit's 48 V input: its LM5069-2 faults and retries,
and the plane latches the unit off) with `unit_hot_swap_clear` to take
the overload away again, `slot_trip` (set the slot trip latch, the way
the module's OV_KILL sets it; it was called `ov_latch` until
2026-11-30), `pgd_loss`, `power_limit_trip`, `ignore_pwr` and `load`.
The same knobs are methods on `FakePlane` (plus `set_standby`, a host
that keeps drawing behind a dark LED), which is how the tests drive
them.

`granite_core::plane::PlaneClient` is what reads the link here: the
simulator polls it every tick, exactly as the firmware does (ADR 0004
decision 5), and the dispatcher's node verbs become its jobs.
`blink_window_ms` is worth setting in any scenario a test waits on: a
real plane ships with 200 / 4000 ms, which makes every wait on a host
LED at least five seconds long.

## The CAN FD link

The transport under those messages is a choice (firmware ADR 0005). The
default is the rev D I2C bus; `--link can`, or `link = "can"` in the
scenario, puts the fake CAN FD bus of `src/can.rs` in between instead:

```toml
link = "can"            # i2c | can

[can]
drop_every = 12         # lose 1 frame in 12; 0 loses nothing
```

Every request, answer, EVENT and SYNC then goes through
`granite_proto::can::segment` and comes back out of a `Reassembler` -
one for the controller, one per plane - so the simulator runs the real
segmentation (decision 3) and the real reassembly rules (decision 4),
not a model of them. A plane with unacknowledged events sends EVENT
from its own node once a second until EV_ACK covers them, which is what
`event_nodes()` reports (decision 6); the controller's SYNC is counted
with its epoch (decision 7).

`--drop-every N` loses every Nth frame on the bus. A message that loses
a segment is never reassembled, so the transaction times out and
ADR 0003's retries are what recovers: `tests/can_link.rs` runs the
client over a bus losing one frame in twelve and asserts it keeps both
planes, their telemetry and its verbs.

## Tests

`cargo test -p granite-sim`; the clock is fake in all but `flow.rs`, so
a soft off that waits two minutes takes a millisecond.

| File | What it holds to account |
|---|---|
| `tests/flow.rs` | the first-boot flow over real HTTP: password, login, `on`, the host behind the slot answering, the node state changing |
| `tests/node_model.rs` | a command from each surface (dispatcher, HTTP, Modbus register write) becomes a plane job and acks on its own id |
| `tests/plane_client.rs` | `PlaneClient` against the simulated planes: discovery, the poll schedule, every verb of ADR 0004 decision 4, resends, reboots, updates |
| `tests/plane_link.rs` | a hand-written client over `PlaneLink`, asserting through the wire rather than the hardware |
| `tests/can_link.rs` | the same client over the fake CAN FD bus, including a bus losing one frame in twelve |
| `tests/crash.rs` | the `[crash]` scenario against the API, the retained payload and the registers (ADR 0007) |

## What is not simulated

- Pull OTA (`{"url":..,"sha256":..}`) is logged and ignored; pushed
  images are checked for the ESP image magic byte only.
- MQTT: the broker summary is static. The topic contract is exercised
  through the `Command`/`Reply` JSON, which is the same code path.
- Modbus TCP: `tests/node_model.rs` puts frames through
  `granite_core::modbus_server` directly, so the map and the command
  translation are covered; the simulator does not open port 502.
- The block switch (ADR 0006): a switch verb is dispatched, and the
  `SideEffect::Switch` it becomes is logged and recorded in
  `Sim::switch_requests` instead of being carried out. There is no fake
  switch serving the captured pages.
- Plane link timing: a transaction is instant and never stretches the
  clock, so the ~20 ms per plane per second of ADR 0003 decision 5 is
  not something the simulator can show. Dropped and corrupted
  transactions are injected, not earned.
- CAN bit timing, arbitration and the error counters of ADR 0005
  decision 8: on the fake bus the frames arrive in the order they were
  sent, or not at all.
