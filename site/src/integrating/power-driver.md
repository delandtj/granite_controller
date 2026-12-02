# Driving power

How a client switches nodes: which controller verb each PDU operation
is, how to submit it, how to learn the outcome, and what the controller
remembers on its own. The verbs themselves, their sequences and every
outcome are in [Controlling nodes](../operation/nodes.md); this page is
the client's side of them.

## Verb mapping

| PDU operation | Controller verb | What the node sees | Duration (defaults) |
|---|---|---|---|
| `port_on` | `on` | Rail on if it was off, wait for the host's power LED, press PWR if it stayed dark. A host already on: nothing happens. | up to about 30 s |
| `port_off` | `off` | Short PWR press (an ACPI shutdown), wait `t_soft_off_s` for the host to go dark, then escalate per the node's `escalation`: by default hold PWR 5 s, then cut the rail if the host is still running. A host already dark: nothing happens. | up to `t_soft_off_s` + 12 s (132 s) |
| `port_cycle` | `cycle` | Rail off, 5 s, rail on, PWR press if the host stays dark. No shutdown. | about 5 s + up to 30 s |
| liveness | `GET /id` | nothing | immediate |

Why these:

- **`port_off` is the graceful `off`.** It shuts the operating system
  down instead of pulling its power, and with the default escalation it
  still ends with the host off: a host that ignores the button is held
  off and then cut. It is slow on purpose; a client that needs the
  power gone now uses `force_off` (hold, then always cut) or
  `force_power_off` (cut, no button) as separate, explicit operations,
  never as a silent fallback of `port_off`.
- **`port_cycle` runs in the device.** The controller and the plane
  run the whole cycle; the client sends one request and nothing it
  does afterwards (or fails to do) can leave the node dark. A node that
  feeds something the client depends on can be cycled safely.
- **`port_on` is `on`, not `power_on`.** `on` covers both kinds of
  motherboard: one that boots when its rail comes up and one that
  waits for its power button. `power_on` is the rail alone.

On a node configured with no front panel (`front_panel: false`), `on`
is the rail, and `off` and `cycle` cut it with no shutdown: the reply
says `rail cut, no shutdown`. The verbs are the same for the client.

## Addressing

The outlet is the node id, `1`..`64` (`8 x plane + slot + 1`). Send the
verb to that id only; the targets `all`, `planeN` and `planeN.unitU`
are for operators and rules, not for a PDU driver. Cold start of a
whole frame after installation or a site power loss is the controller's
own staggered `on_all` (or the boot policies), not a loop of `port_on`
in the client.

## Submitting a verb

```
POST /api/v1/nodes/<node>/<verb>
Authorization: Bearer <token>
```

No body is needed. The reply comes as soon as the controller has
checked the command and handed it to the plane:

```json
200 {"v":1,"id":"api-9","ok":true,"result":"accepted","error":null,"job":12}
400 {"v":1,"id":"api-7","ok":false,"result":null,"error":"node 40 is not present"}
```

- **200 `accepted`** with a `job` number: the plane is running it. This
  is not the outcome.
- **400** with `error`: refused before anything moved. The reasons are
  listed under "Refused at once" in
  [Controlling nodes](../operation/nodes.md#refused-at-once); the ones
  a driver meets are `node N is not present` and
  `node N is on plane P which is not present`. Both mean "no such
  outlet right now"; neither is worth a retry.
- **401**: bad or missing token. **403**: the controller has no admin
  password yet (first setup not done). **404**: a malformed node id or
  an unknown verb, a bug in the client.

### Do not use `?wait=1`

The API can hold the reply until the job ends (`?wait=1`). A driver
must not use it:

- the controller serves HTTP from **one task**: while a request waits,
  it answers nothing else, including the client's own next request and
  the setup page;
- the wait is capped at 30 s, and `off` takes up to `t_soft_off_s` +
  12 s, so the reply falls back to `accepted` anyway.

Submit, then poll, as below.

## Learning the outcome

Poll `GET /api/v1/jobs/<id>` every one to two seconds, with the `id`
the submit answered with (not the `job` number):

```json
{"id":"api-9","state":"done","verb":"off","target":5,"nodes":[5],
 "job":12,"started_ms":20652,"finished_ms":41802,"ok":true,"result":"done"}
```

- While `state` is `pending` it is still running (the node also shows
  `"busy":true`). `state: done` adds `finished_ms`, `ok`, and `result`
  (or `error` when `ok` is false), the same text as the final MQTT ack
  and the `?wait=1` reply.
- A 404 means the controller no longer remembers the command: it keeps
  the last 16 finished ones, and none across a controller reboot. Read
  the node's `power` and `host` from `GET /api/v1/nodes` instead.

The node's own `last_job` in `GET /api/v1/nodes` (or
`GET /api/v1/state`) carries the same outcome for the last command
that touched it:

```json
"last_job":{"id":"api-9","job":12,"verb":"off",
            "started_ms":20652,"finished_ms":41802,"result":"done"}
```

Match it on `id`, never on `job`: the job number is the plane's
counter, and a job the controller starts by itself (putting an
intended-off node back off after a plane lost power) writes a record
of its own with its own id. A `last_job` whose `id` is not the
submitted one means something else has acted on the node since; use
`GET /api/v1/jobs/<id>` for the submitted command.

- `result` is then one of:

| `result` | Meaning for the client |
|---|---|
| `done` | The plane did what was asked. For `off` the host is dark. A hard cut also reads `done` here. |
| `failed: conflict` | Another sequence was already running on that node. Not queued: wait until `busy` is gone and submit again if the operation is still wanted. |
| `failed: <code>` | The sequence did not reach its goal (`busy`, `bad_argument`, `refused`, `failed`). For `on`, see below. |
| `slot latched: <latch>` | `on` or `cycle` brought the rail up and the slot latched (`tripped`, `power_limit_tripped`, `unit_latched_off`): a fault on the node or its module. Report it; do not retry. An operator clears it. |
| `absent: <code>` | The node or its plane was gone when the plane looked. |
| `link_lost` | The plane stopped answering mid-job. The node's state tells what happened. |
| `timed_out` | The plane answered but never finished. |

- Give up after the controller's own limit plus a margin: 120 s for
  `on` and `cycle`, and `t_soft_off_s` + 90 s for `off` (the node's
  `t_soft_off_s` is in the `settings` of `GET /api/v1/nodes`, 120 s
  when the node has no entry). The controller ends every job it accepted
  with `timed_out` by itself at most a minute after the longest the
  sequence can take.

### `on` that fails with the rail up

`on` waits for the host's power LED. On a node whose front-panel cable
is missing, or whose LED never lights, it presses PWR, waits again and
ends `failed` after about 30 s with `cross_check` in the node's
`faults`, while the rail is up and the machine may well be booting. A
driver reports such a node as on but flagged, not as off. The cure is
on the controller (`front_panel: false` for that node, or the cable),
not in the client.

### Reading state without a job

| Node field | PDU meaning |
|---|---|
| `power` | The outlet: `on`, `off`, `starting`; `fault` (latched or held off by the plane); `unknown` (plane not answering). |
| `host` | The machine behind it: `on`, `off`, `sleep`, or `unknown` (rail off, no front panel, or nothing to tell). |
| `w` | Watts on the outlet now. |
| `faults` | Present only when something is set; any entry is worth showing to a human. |

A node missing from `nodes` is not present (empty slot, or its plane is
not answering). Treat it as an outlet that does not exist right now,
not as an error of the controller.

## What the controller remembers

The client's plan is the durable record of which machine is on which
outlet. The controller has its own memory of what each node was last
told, and it acts on it without the client:

- **Rail cuts are remembered.** A node whose rail the controller was
  told to cut (`power_off`, `force_power_off`, an `off` or `force_off`
  that ended with the rail cut, any off on a node with no front panel)
  stays cut: after a plane loses power the controller cuts it again,
  and the node's boot policy does not run for it. Any verb that wants
  the rail up (`on`, `cycle`, `power_on`) clears that memory.
- **A graceful `off` that the host obeyed is not a cut.** The rail
  stays up (standby power: BMC, wake-on-LAN), and nothing is
  remembered. After a site power loss such a node is handled by its
  boot policy (`leave` by default) and by its own BIOS setting for
  power restore. A machine that must stay off across a power loss needs
  either its BIOS set to stay off, or its node's `boot_policy` set to
  `off` ([Nodes and boot policy](../commissioning/nodes.md)), or a
  `force_off` from the client instead of `port_off`.
- **Rules can act.** An installer can enable rules (leak,
  over-temperature) that `force_off` nodes. A client sees that as a
  `last_job` it did not submit.

## Controller reboots

A controller reboot (update, crash, power) changes no rail and presses
no button; the planes keep running. Jobs that were pending when it went
down are not reported: their `last_job` is gone and
`GET /api/v1/jobs/<id>` answers 404. A client that sees
`uptime_s` in `GET /id` go down, or loses the connection while a job
runs, re-reads `GET /api/v1/nodes` and takes the node's `power` and
`host` as the outcome. Job numbers start again after a reboot.

## Concurrency and retries

- One request at a time per controller. The controller has one HTTP
  task; parallel requests queue on it and gain nothing.
- One job per node at a time. A second verb on a busy node fails with
  `failed: conflict`; wait for the first.
- Different nodes run in parallel on the planes: submit to several
  nodes back to back and poll them together.
- `on` and `off` are idempotent: on a node already in that state they
  end `done` and change nothing. `cycle` is not; never resubmit a
  `cycle` whose outcome is unknown without reading the node first.
- Retry a request that got no HTTP reply at all (connection lost) only
  after reading the node: the controller may have accepted it.
