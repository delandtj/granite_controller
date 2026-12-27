# MQTT topics and commands

Topic base: `<topic_root>/<site>/<device>`, by default
`granite/default/granite-xxxxxx`. Every payload is JSON and carries
`"v":1`. The topics are those of the rev C controller plus the block
switch counters; the `state` payload, the node verbs and the events
changed with the plane model. The firmware's own operator guide,
`firmware/docs/mqtt.md`, has the same material at more length.

## Topics

| Topic | Direction | Retained | Payload |
|---|---|---|---|
| `<base>/status` | out | yes | `{"v":1,"online":true,"fw":"0.1.0","ip":"..","uptime_s":N,"boot_reason":"..","boot":"7f3a91c2","ota":"<slot state>","heap":{"free":N,"low":N,"largest":N}}`; the last will writes `{"v":1,"online":false}` |
| `<base>/state` | out | yes | Full snapshot, on change (coalesced 200 ms) and every `t_state_s` |
| `<base>/crash` | out | yes | The crash record: `{"count":N,"unacked":N,"last":{..}\|null}`, republished on every broker session and after every change |
| `<base>/event` | out | no | One event object per message |
| `<base>/log` | out | no | One record per log line at or above `sys.log_level`: `{"v":1,"ts":N,"level":"..","target":"..","msg":".."}`; the planes' own log lines included, see below |
| `<base>/cmd` | in | | A command object |
| `<base>/ack/<id>` | out | no | The reply, published when the command **completes** |
| `<base>/switch/counters` | out | no | Block switch port counters, every `switch.poll.counters_s`; only with a block switch configured |
| `<base>/switch2/counters` | out | no | The same for the second block switch (`switch2`) |

A `log` record whose `target` is `planeN` is not the controller's own:
it is a line of that plane's log ring, read out of the plane (see
`plane_log` below) and filtered by `sys.log_level` like any other. Its
`ts` is when the controller read it; the plane's own clock is in the
text as `[plane <ms> ms]`. The controller reads a plane's ring by
itself after a plane event that says something went wrong (`tripped`,
`unit_hot_swap_latched_off`, `retry_limit_reached`, `power_limit_trip`,
`sequence_failed`, `pgd_lost`, `plane_boot`, `rolled_back`) and after a
plane reboot, at most once every 3 s per plane, and publishes only the
lines it has not seen before.

The block switch topics, its `state` objects, verbs and events are
described in the firmware guide `firmware/docs/switch.md` (sections 8,
9 and 12); this book does not repeat them.

`boot` is this run's boot id: eight lower-case hex digits made from the
random generator at every start and never written to flash, the same
value `GET /id` answers with. A different value between two reads means
the controller restarted, and it is the middle part of every command id
the controller makes (`api-7f3a91c2-9`).

`boot_reason` is one of `power_on`, `software`, `task_watchdog`,
`int_watchdog`, `brown_out`, `panic`, `external`, `unknown`.
`external` is a reset from outside the firmware: the reset pin, or a
computer opening the controller's USB console port.

`<base>/crash` is the record a controller keeps of its own unplanned
restarts, the same JSON as `GET /api/v1/crash` (its fields are in the
HTTP reference). It is retained because the point of it is to be found
later: a subscriber that connects an hour after the reboot still learns
that the controller panicked, what the message was, which image was
running and how long it had been up. `last` is `null` on a controller
that has no record, and the record only changes when something happens
to it: a new crash, an acknowledgement, a clear, or the first clock
sync of that boot filling in `last.boot_unix`. Acknowledging is not an
MQTT command - it is `POST /api/v1/crash/ack` or the console's
`crash ack`.

`heap` is in bytes: `free` now, `low` the least free since boot, and
`largest` the biggest block a single allocation could still get. The
last one is the one that fails a request on a fragmented heap. A
healthy controller with one block switch and no planes sits around
135 KB free; under 32 KB free, or under 16 KB in the largest block, it
publishes a `sys`/`heap_low` event.

## State payload

```json
{"v":1,"ts":13471,
 "nodes":[{"node":9,"name":"web-1","plane":1,"slot":0,"unit":0,
           "power":"on","host":"on","front_panel":true,
           "v":48.0,"a":1.3,"w":62,"w_min":62,"w_max":62,"temp_c":25,
           "energy_wh":0,"module_class":5,"module_id_raw":2815,
           "last_job":{"id":"api-7f3a91c2-11","job":3,"verb":"clear_latch",
                       "started_ms":20652,"finished_ms":20802,
                       "outcome":"done","result":"done"}}, "..."],
 "planes":[{"plane":1,"address":49,"type":"pp48_chained","firmware":"0.1.0",
            "bus_v":48.0,"temp_c":25,"boot_count":1,"uptime_s":12,"image_state":"confirmed",
            "units":[{"unit":0,"present":true,"v":48.0,"a":2.0,"w":96,"temp_c":25},
                     {"unit":1,"present":false,"v":0.0,"a":0.0,"w":0,"temp_c":0}, "..."]}],
 "probes":[{"slot":1,"rom":"28ff000000000001","name":"inlet","temp_c":25.37}],
 "board_temp_c":34.0,"vin_v":12.0,
 "dry_in":[false,false,false,false],
 "link_up":true,"mqtt_connected":true,"uptime_s":4242}
```

`nodes[]` lists every **present** node in id order, and only those: a
slot with no module, behind a missing unit board or on a plane that
does not answer is left out. Do not index it by position; select by
`node`.

| Field | Meaning |
|---|---|
| `node` | Node id 1..64, `8 x (plane address - 0x30) + slot + 1`. |
| `name` | The configured name, or `node<N>`. |
| `plane`, `slot`, `unit` | Where it sits: plane 0..7, slot 0..7, unit board 0..3. |
| `power` | The rail: `off`, `on`, `starting`, `fault`, `absent`, `unknown`. |
| `host` | The host LED: `off`, `on`, `sleep`, `unknown`. `off` needs standby-power evidence as well as a dark LED - see [Controlling nodes](../operation/nodes.md) and the `host_detect_w` setting. On a node with `front_panel: false` it is always `unknown`. |
| `front_panel` | `false` on a node configured with no PWR / RST / LED cable (`front_panel` in its node settings): its verbs are the rail alone, `reset`, `press` and `force_button_off` are refused, and the LED cross-check faults are not reported for it. |
| `busy` | `true` while the plane runs a sequence on the slot; left out otherwise. |
| `intended_off` | `true` when the node is in the controller's intended-OFF set: the controller last commanded this rail off, will cut it again after a plane power loss and skips the node's boot policy. Left out when false. A node that is not present has no entry here at all; `code: intent_cleared` on a rail-on verb is how a client learns such an entry was dropped. |
| `v`, `a`, `w` | Slot volts (0.1 V), amperes (0.1 A) and whole watts. |
| `w_min`, `w_max` | Lowest and highest power since the plane last cleared them, whole watts. |
| `temp_c` | Slot temperature, whole degrees. |
| `energy_wh` | Energy since the plane's first boot, whole watt-hours. |
| `module_class` | Which module the plane read off the slot's ID resistor: `0` none, `1` a shorted ID pin (a module fault), `2` the 2.2k entry, `3` the 4.7k, `4` the 10k (PM-19V-200W rev 0.1), `5` the 22k (PM-19V-250W), `6` the 47k. The table is in the module aux interface document. |
| `module_id_raw` | The same ID as the plane's ADC read it, in counts of 4096 full scale - the raw figure the class was decided from, which is what you check a module against the table's window with. Full scale is an open ID, which is what an empty slot reads. |
| `id_fault` | `true` when the plane refuses the slot over its ID: open, shorted or outside the ID table, so it will not switch the slot on and cuts it if it is on. Left out when false, and deliberately not one of the `faults` below: an empty slot reads an open ID too, and that is `absent`. |
| `faults` | Names of the faults that are set: `absent`, `tripped`, `power_limit`, `retry_limit`, `unit_latched_off`, `cross_check`, `powered_while_off`. Left out when there are none. `powered_while_off` is the plane holding the slot off with its hot-swap still reporting power good for a second or more - the rail is up under a node that should be cut, so `power` reads `on` and not `off`; see the recovery page. `tripped` is the slot trip latch, which has three sources (a short or an overload on the node port, the power limit, or a real overvoltage); it was called `ov_latched` until 2026-11-30. |
| `last_job` | The last job the controller gave this node: `id` (the command id), `origin` when no client asked for it (`reapply`: the controller put an OFF back after a plane lost its state; `boot_policy`; `rule`), `job`, `verb`, `started_ms`, and once it ended `finished_ms`, the typed `outcome` (`done`, `failed`, `absent`, `link_lost`, `timed_out`) with `code` and `latch` where they apply, and `result` (`done`, or `failed: <code>`, `absent: <code>`, `link_lost`, `timed_out`, `slot latched: <latch>`), which is that text rendered. A hard cut reads `done` here and carries no code; the ack, the job record and the event carry the hard cut. Left out until the first command. |

`planes[]` lists every plane that answers: `plane` (0..7), `address`,
`type`, `firmware`, `bus_v` (the plane's input, 0.1 V), `temp_c`,
`boot_count`, `uptime_s`, `image_state`, `sequence_running` and
`intended_state_lost` (both left out when false), and `units[]` with
`unit`, `present`, `latched_off` (left out when false) and the unit's
input `v`, `a`, `w`, `temp_c`.

A plane's `temp_c` is its core (MCU) temperature in whole degrees, and
it is `null` when the plane sends no reading - the core leaves the
record out of its status block when its temperature sensor has no
factory calibration or stops answering, and firmware older than the
sensor never sends it. It is never 0 for "unknown".

The rest:

- `probes[i].temp_c` is `null` when the probe did not answer.
- `dry_in[0]` is dry input 1; `true` = contact closed.
- `board_temp_c`, `vin_v` and `dry_in` are `null` until first read.
  `vin_v` is the controller's own 12 V input.
- `switch` and `switch2` are objects describing the block switch(es);
  each is left out while that switch is not configured
  (`firmware/docs/switch.md` sections 9 and 12).
- The numbers are rounded before they are published so an on-change
  publish does not fire on sensor noise, but they travel as 32-bit
  floats: `1.3` may arrive as `1.2999999523`.

## Commands

```json
{"v":1,"id":"<client chosen>","action":"<name>","target":<target>,"args":{...}}
```

`id` is required and is echoed in the ack topic and payload; use a
fresh, plain one per command (letters, digits, `-`, `_`), because it
becomes a topic level. A command with no `id` or an empty one is
dropped with no ack (a warning goes to the log). A payload that does
not parse but has a usable string `id` is answered on that id with
`bad command: <parser message>`. `v` may be left out; anything but `1`
is refused (`unsupported payload version`). `target` is a node id
`1`..`64`, `"all"`, `"planeN"` (0..7) or `"planeN.unitU"` (unit 0..3),
and defaults to `"all"`: a node verb with no target runs on every
present node, so always write one. `args` may be omitted. Unknown
actions, and targets outside those forms, are rejected.

| `action` | `target` | `args` | Notes |
|---|---|---|---|
| `on` | node, `all` | `hard` | Rail on if needed, PWR if the host stays dark |
| `off` | node, `all` | `no_escalate` | Soft off, escalating per the node's `escalation` unless `no_escalate`. With `hold_then_cut`, a dark slot that keeps drawing more than `nodes.host_running_w` for 2 s is taken to be a running host and its rail is cut (`rail_cut: true`) |
| `force_off` | node, `all` | `no_escalate` | Hold PWR 5 s, then the rail is cut if it is still up, whatever the LED said: always ends with the rail down, with `rail_cut: true` when the controller had to cut it. The verb of the safety rules |
| `force_button_off` | node, `all` | | Hold PWR 5 s and nothing else; the rail is left alone |
| `force_power_off` | node, `all` | | Cut the rail now, no button: `power_off` reported as a hard cut |
| `reset` | node, `all` | | 300 ms RST press |
| `cycle` | node, `all` | `hard` | Rail off 5 s, on, PWR if the host stays dark; `hard` skips the LED wait |
| `press` | node, `all` | `switch` (`pwr` default, or `rst`), `duration_ms` (50..10000, default 300) | Raw press, ignores the LED |
| `on_all` | `all` (any target is ignored) | `hard` | Staggered start of the present nodes that are off, 2 s apart |
| `power_on` | node, `all` | | Rail only |
| `power_off` | node, `all` | | Rail only |
| `clear_latch` | node, `all` | | Clear the slot trip latch |
| `unit_reset` | `planeN.unitU` | | Let the plane's hold on the unit board's hot-swap go |
| `plane_reboot` | `planeN` | | Reboot the plane; slots keep their state |
| `plane_log` | `planeN` (required) | | Read the plane's own log ring; the ack carries `data`: `{"plane", "stale", "lines": [{"uptime_ms", "level", "text"}]}`, see below |
| `rule_ack` | `all` | `rule` | Re-arm a manual rule |
| `probe_scan` | `all` | | Walk the 1-wire bus again; the ROM ids found go to the log. With no probes configured the bus is also walked every 60 s |
| `config_get` | `all` | `section` (optional) | Reply carries the JSON in `data` |
| `config_set` | `all` | `section` (optional), `config` | Same staging rules as HTTP; `result` is `staged` or `saved`. Without `section` it replaces the whole configuration |
| `config_confirm` | `all` | | Make the staged sections permanent; `data` lists them |
| `config_revert` | `all` | | Put the staged sections back now; `data` lists them |
| `ota` | `all` | `url`, `sha256` (64 hex) | Pull an update over `https://` or, saving a TLS session, `http://`; the `sha256` is required either way. Redirects are followed. An `https://` server must chain to `mqtt.ca_pem`, the only CA the pull trusts (empty: effectively none). The setup page and the HTTP API pause while the image comes in |
| `reboot` | `all` | | |
| `factory_reset` | `all` | `confirm` = the device id | |
| `switch_port`, `switch_save`, `switch_reconcile`, `switch_reboot`, `switch_factory_reset` | | see `firmware/docs/switch.md` section 8 | Block switch verbs |

Every node verb takes a node id or `all`. With `all` the controller
submits one plane job per present node, each with that node's own
settings, and acks the command once, when the last of those jobs has
reported; the ack carries the first job id of the group and an error
like `2 of 8 failed: failed` when some of them did not reach their
goal. A node verb sent to a `planeN` or `planeN.unitU` target is
refused with `<verb> needs a single node target`. `args.force` is
accepted from older clients and ignored. What the verbs do, and how
they fail, is in [Controlling nodes](../operation/nodes.md).

On a node with `front_panel: false` the controller picks other plane
commands: `on` is the rail on, `off` and `force_off` cut the rail,
`cycle` is rail off, 5 s, rail on as one job, and the cuts are reported
as a hard cut (`hard_cut: true`, result `rail cut, no shutdown`).
`reset`, `press` and `force_button_off` are refused (`node N has no
front panel, so <verb> reaches nothing`); on `all` they run on the
nodes that have a front panel.

`plane_log` reads the plane's ring for the command and answers with its
lines, oldest first (the plane keeps the last eight). `uptime_ms` is the
plane's clock, `level` the plane's scale (1 error, 2 warn, 3 info).
`stale: true` means the plane did not answer the read and the lines are
the last ones the controller had. Lines not seen before also go out on
`log`. `GET /api/v1/planes/<n>/log` is the same command over HTTP.

Examples:

```json
{"v":1,"id":"c-1","action":"on","target":3}
{"v":1,"id":"c-2","action":"off","target":3,"args":{"no_escalate":true}}
{"v":1,"id":"c-5","action":"cycle","target":10,"args":{"hard":true}}
{"v":1,"id":"c-6","action":"press","target":5,"args":{"switch":"rst","duration_ms":1500}}
{"v":1,"id":"c-7","action":"on_all","target":"all"}
{"v":1,"id":"c-8","action":"power_off","target":12}
{"v":1,"id":"c-9","action":"unit_reset","target":"plane1.unit0"}
{"v":1,"id":"c-10","action":"plane_reboot","target":"plane1"}
{"v":1,"id":"c-16","action":"plane_log","target":"plane1"}
{"v":1,"id":"c-11","action":"rule_ack","args":{"rule":2}}
{"v":1,"id":"c-12","action":"config_get","args":{"section":"nodes"}}
{"v":1,"id":"c-13","action":"config_set","args":{"section":"sys","config":{"log_level":"info"}}}
{"v":1,"id":"c-14","action":"ota","args":{"url":"https://fw.example/granite-0.2.0.bin","sha256":"<64 hex>"}}
{"v":1,"id":"c-15","action":"factory_reset","args":{"confirm":"granite-aabbcc"}}
```

## Acks

A plane verb is acked when the plane reports the job finished; the
`accepted` event (with the `job` number) comes first. The completion
ack carries the **same `job`**, so a client can match the two without
keeping the command id. Every refusal, and most other commands, are
acked at once. The exceptions:

- `ota` is acked when the image is verified (`verified, rebooting into
  the new image`) or the pull failed, at most 600 s later.
- `probe_scan` and the switch verbs are acked `accepted` at once; the
  outcome is in the log and `state.probes`, or in `switch` events.
- `reboot` and `factory_reset` are acked `rebooting` before the
  restart.

```json
{"v":1,"id":"c-1","ok":true,"outcome":"done","result":"done","error":null,"job":12}
{"v":1,"id":"c-2","ok":false,"outcome":"failed","code":"conflict","result":null,"error":"failed: conflict","job":13}
{"v":1,"id":"c-3","ok":false,"outcome":"refused","code":"not_present","result":null,"error":"node 3 is not present"}
{"v":1,"id":"c-12","ok":true,"outcome":"done","result":"ok","error":null,"data":{"nodes":[],"plane_update":"manual","..."}}
```

Every ack carries the typed `outcome`, and `code` and `latch` where
they apply; `ok` is exactly `outcome` being `accepted` or `done`. Act
on those and show `result` / `error` to people: the sentence is
rendered from the typed values and may be reworded, the closed lists
are not. A command over several nodes carries `total` and
`failed_count` instead of a code. The whole table of outcomes and codes
is in
[Driving power](../integrating/power-driver.md#learning-the-outcome).

`result` values: `done` (a plane job that did what was asked),
`rail cut, no shutdown` (a hard cut, with `"hard_cut":true`), `ok`,
`staged`, `saved`, `confirmed`, `reverted`, `accepted` (`probe_scan`
and the switch verbs), `rebooting` (for `reboot` and `factory_reset`),
`verified, rebooting into the new image` (`ota`), `cleared` (a rail-on
verb for a node that is not there but was still in the intended-off
memory: it is taken out, nothing goes to a plane). A plane job's ack also
carries `"rail_cut":true` when the controller cut the rail itself to
finish an `off` or a `force_off`. `error` values for a plane job:
`failed: <code>`, `absent: <code>`, `link_lost`, `timed_out`,
`slot latched: <latch>`, where `<code>` is the plane's result code
(`busy`, `bad_argument`, `conflict`, `not_present`, `refused`,
`failed`) and `<latch>` is `tripped`, `power_limit_tripped` or
`unit_latched_off`: a verb that asked for a rail (`on`, `power_on`,
`cycle`, `clear_latch`) on a slot that then reports a latch. The plane
took the write, but the rail is not carrying. `failed: no_host_light`
is the controller's own: an `on` or a `cycle` with the rail up, PWR
pressed and no power LED seen.

How long a job is given is not a fixed number: it is the longest
sequence the node's own settings allow - an `off` on a node with
`t_soft_off_s` of 3600 gets its hour plus the escalation - with a
margin for the link's resends. Past that the job ends as `timed_out`,
and a little later the ack goes out as `the action did not finish in
time`. The plane carries on either way, and the outcome still reaches
the node's `last_job`.

## Events

Common fields `v`, `ts` (milliseconds since boot), `kind`.

| `kind` | Fields |
|---|---|
| `node_state` | `node`, `power`, `host` (published when either axis changes) |
| `accepted` | `id`, `action`, `target`, `job`, `outcome` (always `accepted`) |
| `action_done` | `id`, `node` (null for a unit, plane or group job), `action`, `outcome` (`done`), `code` (`already`, `hard_cut`) where there is one, `result` (`done`, or `rail cut, no shutdown`); `hard_cut` and `rail_cut` when true |
| `action_failed` | `id`, `node`, `action`, `outcome` (`failed`, `absent`, `link_lost`, `timed_out`; `refused` for a command of a rule or a boot policy that never reached a plane), `code` and `latch` where they apply, `error`; optional `hard_cut`, `rail_cut` (a `force_off` with escalation `none` ends `failed` with the rail cut) |
| `plane` | `what`, and when they apply `address`, `node`, `unit`, `detail`; see below |
| `switch` | `what` (`switch_port`, `switch_reboot`, `switch_unreachable`, `switch_reachable`, `switch_drift`, `switch_reconciled`, `switch_reverted`, `switch_refused`, `switch_mismatch`, `switch_fw_unknown`, `switch_saved`, `switch_mgmt_exposed`, `switch_mgmt_closed`, `switch_node_bound`, `switch_node_moved`, `switch_node_unbound`, `switch_node_mismatch`), and when they apply `switch` (`2` for the second switch), `port`, `node`, `detail`; see `firmware/docs/switch.md` |
| `rule_fired` | `rule`, `name`, `action`, `target`, `value`, `needs_ack` |
| `ota` | `phase` (`started`, `downloading`, `verified`, `failed`, `pending_verify`, `valid`, `rolled_back`), `progress`, `detail` |
| `security` | `what` (`login`, `login_failed`, `login_lockout`, `password_set`, `password_changed`, `token_created`, `token_deleted`, `fleet_key_set`, `device_cert_set`, `mqtt_credentials_set`, `recover_accepted`, `recover_failed`), `detail`, `peer` |
| `config` | `section`, `change` (`set`, `fallback`, `imported`, `staged`, `confirmed`, `reverted`, `factory_reset`), `detail` |
| `sys` | `what` (`heap_low`, `heap_ok`, `coredump`, `crash`), `detail`; see below |
| `fault` | `fault`, `node`, `id`; defined, but not emitted by the current firmware |

The `sys` event is about the controller itself:

| `what` | Meaning |
|---|---|
| `heap_low` | Free heap went under 32 KB, or the largest free block under 16 KB. Once per crossing; the `detail` says which figure tripped and gives both. Report only: nothing is turned off. |
| `heap_ok` | Both figures are back over their threshold plus a quarter of it. |
| `coredump` | This boot follows an unplanned restart and a coredump is in flash. The `detail` is the crash record in one line: the reason, the panic message when there was one, the task that crashed, its program counter and return address, the RISC-V `mcause` and `mtval`, the firmware version and image hash that crashed, the uptime before it and the boot counter. Published once, on the first broker session after the crash; needs `sys.coredump_report` (the default). The dump stays in flash and is downloadable with `GET /api/v1/coredump`. |
| `crash` | The same, for an unplanned restart that left no dump: a brown-out, or a watchdog that did not get one written. Same `detail`, minus the fields a dump would have filled. A brown-out record is how "power" is told from "bug". |

A `heap_low` while an update is running is expected: the image is using
the margin on purpose. One that stays after the update is not.

The `plane` event carries what the plane client learns and what the
planes report. `what` is one of:

| `what` | From | Meaning |
|---|---|---|
| `plane_found` | controller | A plane answered; `detail` has its firmware and boot count. |
| `plane_lost` | controller | A plane stopped answering. |
| `plane_rebooted` | controller | A plane's boot count changed; `detail` has the reset cause and says `intended state lost` after a power loss. |
| `address_collision` | controller | An address keeps answering with corrupt frames, probably two planes on the same straps. |
| `events_lost` | controller | The plane's event ring overflowed; `detail` says how many. |
| `config_pushed`, `config_refused` | controller | The plane config was written, or the plane did not take it. |
| `update_confirmed`, `update_failed` | controller | A plane firmware update ended. |
| `intended_off_reapplied` | controller | After a plane power loss, these nodes (`detail`, comma-separated ids) were commanded off again. |
| `slot_on`, `slot_off`, `pgd_lost`, `tripped`, `power_limit_trip`, `retry_limit_reached`, `led_changed`, `sequence_done`, `sequence_failed`, `slot_id_fault` | plane, per node | What the slot did. `slot_on` and `slot_off` are the rail's own edge, whatever moved it, and come once per edge: a command that changes nothing is silent, and a slot commanded on whose module never powers good never reports `slot_on` (plane firmware from master after 2026-11-29; before that every rail command echoed one of them as well). `slot_id_fault`: the module ID read open, shorted or out of the ID table, so the plane cut the slot and will not switch it on again until a module answers. |
| `unit_present`, `unit_lost`, `unit_reset_seen`, `unit_hot_swap_latched_off` | plane, per unit | What a unit board did. `unit_hot_swap_latched_off` is the plane holding a faulted unit off, once per fault. |
| `plane_boot`, `config_stored`, `update_state_changed`, `image_confirmed`, `rolled_back` | plane | What the plane itself did. |

```json
{"v":1,"ts":602,"kind":"node_state","node":9,"power":"on","host":"on"}
{"v":1,"ts":20647,"kind":"accepted","id":"api-7f3a91c2-9","action":"unit_reset","target":"plane1.unit0","job":1,"outcome":"accepted"}
{"v":1,"ts":20652,"kind":"action_done","id":"api-7f3a91c2-9","node":null,"action":"unit_reset","result":"done","outcome":"done"}
{"v":1,"ts":20652,"kind":"plane","what":"slot_off","address":49,"node":9,"detail":"slot_off"}
{"v":1,"ts":20956,"kind":"plane","what":"plane_rebooted","address":49,"detail":"boot 2, reset cause 4"}
{"v":1,"ts":1500,"kind":"rule_fired","rule":10,"name":"node 4 hot","action":"force_off","target":4,"value":8620,"needs_ack":false}
```

## Session parameters

TLS 1.2 or later with the configured CA, username and password or a
client certificate, QoS from the configuration (default 1), keepalive
30 s, last will on `status`. Reconnects back off from 1 s to 60 s. The
broker is trusted for control: there is no second signature layer on
commands (a `sig` field is reserved for one).

- **Persistent session.** Clean session is off, so the broker keeps the
  `cmd` subscription while the controller is away: commands published
  while it is offline are delivered, and run, when it reconnects. Never
  publish `cmd` retained, and do not leave commands for an offline
  controller that should not run later.
- **2048 bytes per command.** A bigger message is dropped with a
  warning in the log and no ack. A `config_set` carrying a CA
  certificate or a whole configuration easily passes that: use the
  HTTPS API for those.
- **While the session is down** the last 64 events are held and sent
  on reconnect. Acks are not held: one that falls due while the session
  is down is lost.
