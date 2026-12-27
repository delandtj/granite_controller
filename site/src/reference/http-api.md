# HTTP API

HTTPS on port 443 with the device certificate. Plain HTTP on port 80
serves only `/id` and a redirect. All bodies are JSON unless noted;
request bodies are limited to 64 KiB except the firmware upload.

## Authentication

| Class | Routes | How |
|---|---|---|
| Public | `/id`, `/recover`, `/api/v1/session`, static assets | none |
| Password setup | `POST /api/v1/security/password` | public until a password exists, then authenticated |
| Authenticated | everything else under `/api/v1` | session cookie `granite_session` or `Authorization: Bearer <token>` |

- Before a password exists every authenticated route returns 403 and
  login returns 409.
- A missing or bad credential returns 401 with
  `WWW-Authenticate: Bearer realm="granite"`.
- Login lockout: after `sec.max_login_fails` (5) failures, 429 for
  `sec.lockout_s` (60 s).
- Session cookie: 32 random bytes, `HttpOnly; Secure; SameSite=Strict`,
  lifetime `sec.session_hours` (12 h), kept in RAM (a reboot logs
  everyone out).
- API tokens: 32 random bytes shown once, stored hashed. Preferred
  over the cookie when both are sent.
- A client may install a value of its own instead, so every controller
  of a fleet accepts one secret: `token` in the body of
  `POST /api/v1/security/tokens`, or
  `PUT /api/v1/security/tokens/<name>`. 32 to 128 characters out of
  `A-Z a-z 0-9 _ -`; anything else is 400. The value is stored hashed
  like a generated one, never echoed and never logged.

## Routes

| Method | Path | Auth | Purpose |
|---|---|---|---|
| GET | `/id` | none | Identity: `device`, `boot`, `mac`, `fw`, `fw_commit`, `fw_built`, `cert_sha256`, `nonce`, `password_set`, `uptime_s`, `ota{running,state,pending_verify}`, `modbus_map_version`, `v`. `fw_commit` is the commit the image was built from (short hash, `+dirty` when built from uncommitted firmware changes), `fw_built` its build time (ISO 8601 UTC); both are `null` on images from before 2026-12-13 and in the simulator. `boot` is this run's boot id: eight lower-case hex digits made at start and kept in RAM, so a different value between two reads means the controller restarted |
| POST | `/recover` | none | Factory reset with `{"token":..}` or `{"device","nonce","sig"}`; 1 attempt per minute |
| POST | `/api/v1/session` | none | Login `{"password":..}` -> `{ok, session_hours}` + cookie |
| DELETE | `/api/v1/session` | none | Logout |
| GET | `/api/v1/session` | none | `{ok, authenticated, password_set, locked_out, lockout_left_s}` |
| GET | `/api/v1/status` | yes | Status page data: identity, `boot_reason`, `uptime_s`, `free_heap`, `state`, `net`, `mqtt`, `ota`, `staged`, `modbus` |
| GET | `/api/v1/state` | yes | The state snapshot (same as the MQTT `state` payload) |
| GET | `/api/v1/nodes` | yes | `{ok, settings: <nodes section>, nodes: [...], verbs: [...]}`; `nodes` is the `nodes` array of the state payload, `verbs` the fourteen plane verbs |
| POST | `/api/v1/nodes/<target>/<verb>` | yes | Submit a plane verb. `<target>` is a node id `1`..`64`, `all`, `planeN` or `planeN.unitU`; `<verb>` is one of `on`, `off`, `force_off`, `force_button_off`, `force_power_off`, `reset`, `cycle`, `press`, `on_all`, `power_on`, `power_off`, `clear_latch`, `unit_reset`, `plane_reboot`. The body is the `args` object, bare or as `{"args":{..}}` (optional). 200 with `accepted` and the `job` id, 400 when refused. Add `?wait=1` to hold the reply until the plane reports (30 s cap, see below). An unknown verb or a malformed target is a 404 |
| GET | `/api/v1/jobs/<id>` | yes | One submitted command by the `id` its submit answered with: `{id, state, verb, target, nodes, job, started_ms}`, `state` `pending` or `done`; once `done` also `finished_ms`, `ok`, the typed `outcome` with `code` and `latch` where they apply, `total` and `failed_count` for a group, and `result` or `error` (the same text as the final ack), plus `hard_cut` / `rail_cut` when true, and `origin` when no client asked for it (`reapply`, `boot_policy`, `rule`). 404 for a command the controller no longer remembers (it keeps the last 16 finished, and none across a reboot - an id carries the boot it was made in, so one from before a restart can never match) and for one whose submit was already final (a refusal, or `done` with nothing to do) |
| GET | `/api/v1/planes` | yes | `{ok, planes: [...], update_policy}`; `planes` is the `planes` array of the state payload |
| GET | `/api/v1/planes/<0-7>` | yes | `{ok, plane: {..}, nodes: [..]}`: the controller's full model of one plane and its present nodes, in raw plane units (see below); 404 if the plane does not answer |
| GET | `/api/v1/planes/<0-7>/units` | yes | `{ok, plane, units: [..]}`: the unit boards of one plane, raw units; 404 if the plane does not answer |
| GET | `/api/v1/planes/<0-7>/log` | yes | `{ok, plane, lines: [{uptime_ms, level, text}], stale}`: the plane's own log ring, read for this request (see below); 404 if the plane does not answer, 409 if the read is refused |
| POST | `/api/v1/cmd` | yes | A raw command, identical to the MQTT `cmd` payload |
| GET | `/api/v1/config` | yes | Full export (no secrets) |
| PUT | `/api/v1/config` | yes | Import a full document |
| GET | `/api/v1/config/<section>` | yes | One of `net`, `mqtt`, `switch`, `switch2`, `nodes`, `rules`, `sec`, `sys` |
| PUT | `/api/v1/config/<section>` | yes | Validate, then stage (`net`, `mqtt`, `sec`, `switch`, `switch2`) or save; `{ok, section, staged, confirm_s}` |
| POST | `/api/v1/config/confirm` | yes | Make staged sections permanent; 409 if nothing is staged |
| POST | `/api/v1/config/revert` | yes | Drop staged sections; 409 if nothing is staged |
| GET | `/api/v1/config/export` | yes | Same as GET config, as a download |
| POST | `/api/v1/config/import` | yes | Import; `{ok, saved:[..], staged:[..], confirm_s}` |
| GET | `/api/v1/rules` | yes | The rules section |
| PUT | `/api/v1/rules` | yes | `{"rules":[..]}` or a bare array |
| POST | `/api/v1/rules/<id>/ack` | yes | Acknowledge a manual rule |
| POST | `/api/v1/probes/scan` | yes | Walk the 1-wire bus again: `accepted` at once, the controller walks the bus within a second and logs the ROM ids it found (see the MQTT `probe_scan`) |
| GET | `/api/v1/firmware` | yes | `{running, state, pending_verify, validate_left_s, slots[{label,state,version,commit,built,image,size}], key_id, rollback_available}`. Slot `state`: `running`, `valid`, `new` (boots at the next restart), `pending_verify`, `invalid`, `aborted`, `unknown` (an image the OTA records say nothing about), `empty`. `commit` and `built` are null for an image from before 2026-12-27; `image` and `key_id` are the first 16 hex of the ELF SHA-256 |
| POST | `/api/v1/firmware/upload` | yes | Raw `.bin` body -> `{ok, slot, bytes, reboot_required}`; 503 while another update or a switch page read holds the controller's memory |
| POST | `/api/v1/firmware/rollback` | yes | Mark the running image invalid and reboot into the other slot |
| POST | `/api/v1/firmware/mark-valid` | yes | End probation early |
| POST | `/api/v1/reboot` | yes | Planned reboot; node power untouched |
| POST | `/api/v1/factory-reset` | yes | `{"confirm":"<device id>"}` |
| POST | `/api/v1/security/password` | setup | `{"password":..}` (min 8); first call returns `{ok, first_boot:true, recovery_token}`; later calls take `current` |
| GET | `/api/v1/security/tokens` | yes | `{tokens:[{name, created_s}]}` |
| POST | `/api/v1/security/tokens` | yes | `{"name":..}` -> `{ok, name, token}` (shown once; 409 on a duplicate name). With `{"name","token"}` the client's own value is stored instead and the reply is `{ok, name}`, without it |
| PUT | `/api/v1/security/tokens/<name>` | yes | `{"token":..}`: install that value under that name, creating or replacing it -> `{ok, name, replaced}`. Idempotent, for a provisioning script; the old value stops working at once |
| DELETE | `/api/v1/security/tokens/<name>` | yes | Revoke |
| PUT | `/api/v1/security/fleet-key` | yes | `{"pem":..}`; saved directly. Any session or API token may replace it; the password is not asked again |
| PUT | `/api/v1/security/cert` | yes | `{"cert_pem","key_pem"}` -> `{ok, cert_sha256}`; loaded by the HTTPS server at the next reboot |
| GET | `/api/v1/security/modbus-allowlist` | yes | The `sec.modbus` object |
| PUT | `/api/v1/security/modbus-allowlist` | yes | Same object; staged as part of `sec` |
| PUT | `/api/v1/security/mqtt-credentials` | yes | Any of `username`, `password`, `client_cert_pem`, `client_key_pem`; an empty string clears; 204 |
| GET | `/api/v1/switch/ports` | yes | `{ok, switches:[{switch, reachable}], ports:[{switch, port, enabled, link, speed, vlan_mode, vlan, node}]}`: both block switches, read-only. `switch` is 1 or 2; a switch that is not configured contributes nothing, so a controller without one answers with empty arrays. `vlan` and `node` are null when unknown |
| GET | `/api/v1/switch/hosts` | yes | `{ok, hosts:[{switch, port, mac, vlan, node}]}`: one entry per MAC the switches have learned, `vlan` the port's VLAN |
| GET | `/api/v1/log/tail?lines=N` | yes | text/plain, 1..500 lines, default 100 |
| GET | `/api/v1/coredump` | yes | The raw coredump partition as `application/octet-stream` (`coredump.elf`), streamed from flash; 404 when there is no valid dump |
| GET | `/api/v1/crash` | yes | The crash record: `{ok, count, unacked, last}`, `last` null when there is none |
| POST | `/api/v1/crash/ack` | yes | Acknowledge it: `unacked` to 0. `{"clear":true}` also zeroes `count` and drops `last`. Replies with the record and `cleared`; both are security-logged |
| GET | anything else | none | Static asset of the setup page |

An unknown path under `/api` returns 404; a wrong method on a known
path returns 405.

## Reply shape

Node actions, `/api/v1/cmd`, `/recover`, reboot and factory reset
return the same reply object MQTT publishes as an ack:

```json
{"v":1,"id":"api-7f3a91c2-9","ok":true,"outcome":"accepted","result":"accepted","error":null,"job":1}
{"v":1,"id":"api-7f3a91c2-10","ok":false,"outcome":"refused","code":"plane_not_present","result":null,"error":"node 40 is on plane 4 which is not present"}
{"v":1,"id":"api-7f3a91c2-11","ok":false,"outcome":"refused","code":"bad_target","result":null,"error":"this action needs a plane target"}
```

**`outcome` and `code` are what a client acts on; `result` and `error`
are the same thing in words, for people.** `outcome` is always present
and is one of `accepted`, `done`, `refused`, `failed`, `absent`,
`link_lost`, `timed_out`; `ok` is exactly `accepted` or `done`.
`code` is present when there is a reason to name and `latch` when
`code` is `latched`; both are closed lists, a code never changes
meaning, and a client reads a code it does not know as "no code". The
sentence is rendered from those values alone, so the two cannot
disagree. The whole table of codes, texts and what each means is in
[Driving power](../integrating/power-driver.md#learning-the-outcome).
A 400 with no `outcome` at all is a malformed request, not a refusal.

`result` is `accepted` for anything queued (every plane verb, OTA,
reboot), with `job` set for a plane verb; `ok`, `staged` or `saved` for
configuration. A command that is not a node verb carries `outcome`
(`done` or `refused`) and no code. A completed plane job (an MQTT ack,
or a `?wait=1` reply) has two more fields, present only when they are
true:
`hard_cut` (the verb took the host's power away with no shutdown tried:
`force_power_off`, or `off`, `force_off` and `cycle` on a node with no
front panel; `result` then reads `rail cut, no shutdown`; never on a
node whose rail was already off, where every off verb ends `done`
without a write) and
`rail_cut` (the controller cut the slot's rail itself to finish an
`off` or a `force_off`). A command with `data` (`config_get`,
`plane_log`) carries it in `data`. A node verb on target `all` becomes one job per present
node, and `job` is the first of the group; its finished reply carries
`total` (how many jobs) and `failed_count` (how many did not end
`done`) instead of a `code`, and `outcome` is the worst of the group.
A refusal has `ok: false`, `outcome: refused`, a `code` and the reason
in `error`. The outcome of a plane job is not in the
HTTP reply: poll `GET /api/v1/jobs/<id>` with the reply's `id`, read
`nodes[i].last_job` in `/api/v1/state`, or follow the MQTT `event` and
`ack` topics. See
[Controlling nodes](../operation/nodes.md) for the outcomes and the
reasons.

### `?wait=1` on a node action

`POST /api/v1/nodes/<target>/<verb>?wait=1` (also `wait=true`,
`wait=yes`) holds the reply until the plane reports the job, and
answers with the outcome instead of the queue ack: 200 with
`"outcome":"done"` and `"result":"done"` (or `code: hard_cut` and
`rail cut, no shutdown`), or 400 with `"outcome":"failed"` and
`"code":"conflict"` (`"error":"failed: conflict"`), `absent` with
`not_present`, `link_lost`, `latched` with `"latch":"tripped"` and so
on, `job` set in both. `code: latched` with its `latch` (`tripped`,
`power_limit`, `unit_latched_off`; the text spells the plane's bit
name, `power_limit_tripped`) is a verb that asked for a rail (`on`,
`power_on`, `cycle`, `clear_latch`) on a slot that then reports a
latch: the plane took the write, but the rail is not carrying.
`code: no_host_light` is an `on` or a `cycle` with the rail up and no
power LED seen. It
is meant for scripts that would otherwise poll `/api/v1/state`.

Two limits:

- The wait is capped at 30 seconds. A longer job - a soft `off` that
  waits the node's `t_soft_off_s` for its host, or a verb on `all` that
  waits for every node of the group - keeps running and the reply falls
  back to `accepted`, so `?wait=1` never replaces reading
  `nodes[i].last_job`.
- The controller runs one HTTP server task, so a waiting request
  answers nothing else while it waits: the setup page stalls for as
  long as the action takes. Use it from scripts, not from a browser
  tab, and not in parallel.

An escalation inside `off` runs on the plane as part of the same job,
so the reply is the job's one final outcome, which is also what the
MQTT ack reports.

## Plane routes

`/api/v1/planes/<n>` and `/api/v1/planes/<n>/units` return the
controller's model of the plane as it reads it from the link, not the
rounded state payload: `volts` in 10 mV, `amps` in mA, `watts` in 0.1 W,
`temperature` and `core_temperature` in 0.1 C (`core_temperature` is
`null` when the plane core sends no reading), `energy_joules` with the
`energy_boot_count` it belongs to, plus bookkeeping such as `ts_ms`,
`config_hash`, `serial`, `bootloader`, `segment_errors` and
`times_lost`. For dashboards use `/api/v1/state` or `/api/v1/planes`,
which carry the same data in volts, amperes, watts and degrees.

`/api/v1/planes/<n>/log` is the plane's own account of what it did,
the only one there is without a debug probe on the plane core. It runs
the same `plane_log` command as MQTT: the controller reads the plane's
log ring for the request and answers with its lines, oldest first (the
plane keeps the last eight). `uptime_ms` is the plane's clock, `level`
the plane's scale (1 error, 2 warn, 3 info). `stale: true` means the
plane did not answer the read and the lines are the last ones the
controller had, possibly none. The controller also reads the ring by
itself after a plane event that says something went wrong and after a
plane reboot; those lines go to the controller's log (`target`
`planeN`), so they show in `GET /api/v1/log/tail` and on the MQTT `log`
topic.

## Status payload fields

| Object | Fields |
|---|---|
| `net` | `link_up`, `ip_mode` (`dhcp`, `static`, `autoip`), `ip`, `netmask`, `gateway`, `dns[]`, `hostname`, `dhcp_fallback`, `sntp_synced` |
| `mqtt` | `enabled`, `connected`, `broker` (`host:port`), `last_error` |
| `ota` | as `/api/v1/firmware` |
| `staged` | `sections[]`, `seconds_left` |
| `modbus` | the `sec.modbus` object |
| `crash` | `count`, `unacked`, `last` (null when there is no record): the same block as `GET /api/v1/crash` |

The crash record, field by field:

| Field | Meaning |
|---|---|
| `count`, `unacked` | Unplanned restarts in total, and those nobody has acknowledged |
| `last.reason` | `panic`, `task_watchdog`, `int_watchdog`, `brown_out`, `unknown` (the names `boot_reason` uses). A planned restart (reboot, OTA, factory reset, reset pin, USB console port) writes no record |
| `last.panic` | The panic message and `file:line:col`, with the task name; only for `reason: "panic"` |
| `last.task`, `last.pc`, `last.ra`, `last.cause`, `last.mtval` | From the coredump summary; absent (`null`, `0`) when no dump was written |
| `last.image_sha` | First 16 hex of the crashed image's ELF SHA-256: the `key_id` of `/api/v1/firmware` for that image |
| `last.fw` | Version of the image that crashed, which after an OTA is not the running one |
| `last.uptime_s` | Uptime before the crash; `null` when the RTC memory did not survive (power loss) |
| `last.boot_unix` | Wall time of the reboot, filled in at the first NTP sync of that boot; `null` when it never synced |
| `last.boot_count` | Boot counter value of the boot that recorded it |
| `last.dump` | Whether `/api/v1/coredump` has a dump for this crash. False when the reset wrote none, even if an older crash's dump is still in flash |

## Walkthrough

```sh
B=https://granite-37adc7.local
curl -sk $B/id
curl -sk -X POST -d '{"password":"correct horse battery"}' $B/api/v1/security/password
curl -sk -c jar -X POST -d '{"password":"correct horse battery"}' $B/api/v1/session
curl -sk -b jar -X POST -d '{"name":"ops"}' $B/api/v1/security/tokens
T=<token from the previous reply>
curl -sk -H "Authorization: Bearer $T" $B/api/v1/status
curl -sk -H "Authorization: Bearer $T" $B/api/v1/planes
curl -sk -H "Authorization: Bearer $T" -X POST $B/api/v1/nodes/3/on
curl -sk -H "Authorization: Bearer $T" $B/api/v1/config/export -o granite-37adc7-config.json
```

The same sequence runs against the simulator
(`cargo run -p granite-sim -- serve --scenario
granite-sim/scenarios/two-planes.toml`, `https://127.0.0.1:8443`) with
no hardware: the scenario puts two simulated planes on the link.
