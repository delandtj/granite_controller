# ADR 0009: A typed outcome on every command reply, and ids that survive a reboot

Status: accepted, 2026-12-04; built in "a typed outcome, a code and a
latch on every command reply; command ids with a boot id".

## Context

How a command ended is told in a sentence. `Reply.result` and
`Reply.error` (`granite-core/src/msg.rs`), the same two fields of
`JobRecord`, the `result` of a node's `last_job` (`jobs.rs`) and the
`result` / `error` of the `action_done` / `action_failed` events all
carry free text, built in several places:

| Text | Built in |
|---|---|
| `accepted` | `Reply::accepted` |
| `done`, `failed`, `absent`, `link_lost`, `timed_out` | `JobOutcome::as_str` |
| `failed: <code>`, `absent: <code>` | `Reply::of_outcome` |
| `slot latched: <latch>` | the plane client, as a job's detail |
| `rail cut, no shutdown` | `HARD_CUT_TEXT`, substituted in `JobLog::finish` |
| `<n> of <m> failed: <outcome>` | `JobLog::finish` |
| `cleared` | `dispatch.rs`, `clear_absent_intent` |
| `node N is not present`, `node N is on plane P which is not present`, `<verb> needs a single node target`, `node N has no front panel, so <verb> reaches nothing`, ... | `dispatch.rs`, as `String` errors |

A client that wants to act on the outcome parses these. The first
client does: `my_granite_pdu_lib` of the metal provider matches
`"done"`, `"rail cut, no shutdown"` and the prefixes `"slot latched:"`,
`"failed:"`, `"absent:"`. A reworded sentence breaks it silently.

Three more things follow from the same looseness:

- **A refusal and a malformed request are both HTTP 400**
  (`reply_response` in `api.rs`: `if reply.ok { 200 } else { 400 }`).
  "No such outlet right now" and "the client has a bug" differ only in
  the text.
- **Command ids restart at every boot.** `Auth::next_command_id` makes
  `api-<n>` from a counter in RAM. After a reboot `api-9` exists again,
  and `GET /api/v1/jobs/<id>` and a match on `last_job.id` are plain
  string comparisons: a client polling an id from before the reboot can
  be handed another command's record.
- **The same latch has two spellings**: `power_limit_tripped` in an
  outcome text (`SlotLatch`), `power_limit` as a fault name.

Separately, the intended-OFF set (`plane/intent.rs`) decides what
happens to a node after a plane power loss, and no route shows it: it
reaches the outside only as the `intended_off_reapplied` event, after
the fact, on MQTT.

## Decision

Every place that reports the end of a command carries the same typed
fields next to the existing text: an `outcome` from a closed list, a
`code` from a closed list, and a `latch` where one applies. The text is
kept and is rendered from the typed values, so the two cannot disagree.
Command ids made by the controller carry a per-boot id, so an id is
never reused. A node says whether it is in the intended-OFF set.

Everything is additive. The payload version stays `1`, HTTP statuses
stay as they are, and a client that reads only `ok`, `result` and
`error` sees no change except longer command ids.

## Components

### 1. `outcome` (`granite-core::msg`)

```rust
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Accepted,   // handed to the plane; not an end
    Done,       // did what was asked, or there was nothing to do
    Refused,    // checked and turned down; nothing was sent, no job
    Failed,     // a plane refused it or the sequence did not reach its goal
    Absent,     // the node, unit or plane was gone when the plane looked
    LinkLost,   // the plane stopped answering before it reported
    TimedOut,   // the plane answered but never finished
}
```

It is `JobOutcome` (`plane/command.rs`) plus the two states that type
lacks. `JobOutcome` stays the plane-level type; `Outcome` is the wire
type and `From<JobOutcome>` maps the five shared values.

Rules:

- `ok` is true exactly for `accepted` and `done`.
- `accepted` appears only on a submit reply and on the `accepted`
  event. A finished command never reads `accepted`.
- `refused` appears only on a submit reply. A refused command has no
  job and no `JobRecord`.

### 2. `code`

Optional, snake_case, from one closed enum `Code`. What it may be
depends on the outcome:

| `outcome` | `code` | Meaning | Text today |
|---|---|---|---|
| `done` | (none) | The sequence ran and reached its goal. | `done` |
| `done` | `already` | Nothing was written: the node was already there. Set where the controller knows it (today: an off verb on a rail that is already off, `FinishedJob::already_off`). | `done` |
| `done` | `hard_cut` | Power was taken without a shutdown (node with no front panel). | `rail cut, no shutdown` |
| `done` | `intent_cleared` | The node is not present; its intended-OFF entry was dropped. No job. | `cleared` |
| `refused` | `not_present` | The node is not present. | `node N is not present` |
| `refused` | `plane_not_present` | The node's plane, or the named plane, is not present. | `node N is on plane P which is not present`, `plane P is not present` |
| `refused` | `unit_not_present` | The named unit is not present. | `unit U of plane P is not present` |
| `refused` | `none_present` | A group target with no present node. | `no node is present` |
| `refused` | `bad_target` | The target is not one this verb takes. | `N is not a node id`, `X is not a target`, `<verb> needs a single node target`, `this action needs a plane target`, `this action needs a unit target`, `X is not a node action` |
| `refused` | `no_front_panel` | The verb presses a button the node does not have. | `node N has no front panel, so <verb> reaches nothing` |
| `refused` | `bad_argument` | An argument is missing or out of range. | the argument errors of `press` |
| `failed` | `conflict` | Another sequence was running on the node. Not queued. | `failed: conflict` |
| `failed` | `busy`, `bad_argument`, `not_present`, `refused`, `failed` | The plane's result code, unchanged. | `failed: <code>` |
| `failed` | `latched` | A rail-on verb ended with the slot latched; see `latch`. | `slot latched: <latch>` |
| `refused` | `busy` | 64 commands are running already; nothing was sent. Submit again when one has ended. Added 2026-12-27 (ADR 0008). | `too many commands are running` |
| `failed` | `no_host_light` | `on` or `cycle`: the rail is up, PWR was pressed and the host's power LED never lit (the plane reports `NO_LED_AFTER_CYCLE`). Added 2026-12-27; read `failed` before. | `failed: no_host_light` |
| `absent` | `not_present`, `plane_not_present`, `unit_not_present` | What was gone. | `absent: <code>` |
| `link_lost`, `timed_out` | (none) | | `link_lost`, `timed_out` |

A code is added to the enum when a new reason appears; a code never
changes meaning. A client treats an unknown code as "no code".

Commands that are not node verbs (`config_set`, `rule_ack`, `ota`,
`switch_*`, ...) carry `outcome` (`done` or `refused`) and no `code`.
Their results (`ok`, `staged`, `saved`, `confirmed`, `reverted`) and
errors stay text; giving them codes is a later inventory.

### 3. `latch`

Present exactly when `code` is `latched`. Values: `tripped`,
`power_limit`, `unit_latched_off`: the fault names
(`NodeFaultsObs`), not the `SlotLatch` text names. The text keeps
`slot latched: power_limit_tripped`; the typed field ends the double
spelling without renaming anything that exists.

### 4. The boot id and the command id

- `boot`: eight lower-case hex digits, four bytes from the hardware
  random generator, made once at start. Nothing is written to flash.
- It is published as `boot` in `GET /id` and in the retained MQTT
  `status` payload.
- `Auth::next_command_id(prefix)` answers `<prefix>-<boot>-<n>`, for
  example `api-7f3a91c2-9`. `n` still counts from 1 within a boot.
- An id a client brings itself (MQTT `cmd`, `POST /api/v1/cmd` with an
  `id`) is used as given.

Consequences for a reader: an id from an earlier boot matches nothing
(`GET /api/v1/jobs/<id>` answers 404), and `boot` changing between two
reads of `/id` is the statement "the controller restarted", firmer than
`uptime_s` going down.

Ids the controller makes for its own jobs (ADR 0008: `reapply-<n>`,
`boot-<n>`, `rule-<n>`) take the same form when that ADR is built. (As built: only the
re-apply does, `reapply-<boot>-<n>`.)

### 5. Where the fields appear

One struct, flattened into each carrier so the names are the same
everywhere:

```rust
pub struct End {
    pub outcome: Outcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<Code>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latch: Option<Latch>,
}
```

| Carrier | Today | Gains |
|---|---|---|
| `Reply` (HTTP submit, `?wait=1`, MQTT `ack/<id>`) | `ok`, `result`, `error`, `job`, `hard_cut`, `rail_cut` | `outcome`, `code`, `latch`; `total`, `failed_count` for a group |
| `JobRecord` (`GET /api/v1/jobs/<id>`) | `state`, `ok`, `result`, `error`, ... | the same, once `state` is `done` |
| `LastJob` (`last_job` of a node) | `id`, `job`, `verb`, `result`, times | `outcome`, `code`, `latch`, once finished |
| `EventKind::Accepted`, `ActionDone`, `ActionFailed` | `result` or `error` | `outcome`, `code`, `latch` |

For a command on more than one node (`all`, `planeN`, `on_all`):
`total` is the number of jobs and `failed_count` how many did not end
`done`; `outcome` is the worst of them, as today; `code` and `latch`
are left out. The text keeps `<n> of <m> failed: <outcome>`.

`hard_cut` and `rail_cut` stay. `code: hard_cut` says the same as the
`hard_cut` flag on a `done`; the flag is kept for the clients that read
it and for the failed case, where `code` is taken by the reason.

### 6. `intended_off` on a node

`NodeStatePayload` gains `intended_off: bool`, serialised only when
true: the node is in the controller's intended-OFF set and will be cut
again after a plane power loss, with its boot policy skipped. It is in
`GET /api/v1/nodes`, `GET /api/v1/state` and the retained MQTT `state`.
An entry for a node that is not present is not shown (the node has no
payload); `code: intent_cleared` is how a client learns it dropped one.

### 7. One renderer for the text

`result` and `error` are produced by one function from `End` and the
group counts (`impl Display`), replacing the `format!` calls listed
under Context. The strings it produces are byte for byte the ones of
today, which a table-driven test pins. Refusals in `dispatch.rs` become
a `Refusal { code: Code, text: String }` instead of a `String`, so the
existing sentences keep their node and plane numbers.

### 8. What does not change

- HTTP status: 200 for `ok`, 400 otherwise, 404 for an unknown route or
  a forgotten command. A client tells a refusal from a malformed
  request by `outcome: refused` being present.
- Modbus: `last_result` and the map version.
- `?wait=1`, the 16-command ring, one job per node, `state` of a
  `JobRecord`.
- The payload version `v`.

### 9. The simulator

`granite-sim serve` uses the same core types, so it serves the new
fields with no work of its own. Its boot id is random per run, or fixed
by a scenario key `boot = "..."` so that tests can compare whole
payloads.

## Examples

```json
POST /api/v1/nodes/5/on
200 {"v":1,"id":"api-7f3a91c2-9","ok":true,"outcome":"accepted",
     "result":"accepted","error":null,"job":12}

POST /api/v1/nodes/40/on
400 {"v":1,"id":"api-7f3a91c2-10","ok":false,"outcome":"refused",
     "code":"not_present","result":null,"error":"node 40 is not present"}

GET /api/v1/jobs/api-7f3a91c2-9
200 {"id":"api-7f3a91c2-9","state":"done","verb":"on","target":5,
     "nodes":[5],"job":12,"started_ms":20652,"finished_ms":35802,
     "ok":false,"outcome":"failed","code":"latched","latch":"tripped",
     "error":"slot latched: tripped"}

"last_job":{"id":"api-7f3a91c2-11","job":14,"verb":"off",
            "started_ms":40100,"finished_ms":40160,
            "outcome":"done","code":"already","result":"done"}

GET /api/v1/jobs/api-7f3a91c2-12        (target all, 8 nodes)
200 {"id":"api-7f3a91c2-12","state":"done","verb":"off","target":"all",
     "nodes":[1,2,3,4,5,6,7,8],"job":15,"ok":false,"outcome":"failed",
     "total":8,"failed_count":3,"error":"3 of 8 failed: failed"}

GET /id
200 {"device":"granite-37adc7","boot":"7f3a91c2","uptime_s":4242,"v":1}
```

## Consequences

- A client switches on `outcome` and `code` and shows `result` /
  `error` to people. `my_granite_pdu_lib` can drop its string matching
  (brief for its maintainer: `docs/metal-reply-shape-brief.md`).
- Sentences can be reworded later without breaking a client that has
  moved to the typed fields. Until the known clients have moved, the
  renderer's test keeps them fixed.
- Command ids get nine characters longer. Anything that takes the
  number after the last `-` still gets `n`; anything that assumed
  `api-<n>` as the whole form does not.
- The MQTT `ack/<id>` topic of an HTTP command changes with the id. No
  one subscribes to those by a known id (the id is made by the
  controller), so nothing depends on it.
- ADR 0008 gets simpler: its `JobEnd` is `End`, and `last_job` derived
  from the command table carries the typed fields for free. This ADR
  can be built before 0008 and does not depend on it.
- About 40 bytes more per finished `last_job` in the state payload.

## Verification

- A table test over every row of the `code` table: the typed value
  renders to the listed text, and the text of today's tests
  (`jobs.rs`, `dispatch.rs`, `tests/api.rs`) is unchanged.
- `ok == matches!(outcome, Accepted | Done)` holds for every `Reply`
  the test suite produces.
- A `latched` code always has a `latch`, and nothing else has one.
- Two simulated boots: an id from the first answers 404 on the second;
  `boot` in `/id` differs.
- `intended_off` is true after `force_power_off`, false after a
  following `on` whatever its outcome, and absent after a graceful
  `off` that the host obeyed.
- The book pages `site/src/integrating/power-driver.md` and
  `site/src/reference/http-api.md`, and `ontology/granite.md`, describe
  the typed fields as the thing to act on and the text as for people.

## Out of scope

- Codes for commands that are not node verbs.
- Changing HTTP statuses (a refusal as 409).
- Renaming `SlotLatch`'s text names or the `action` field.
- `already` for no-ops that only the plane knows about (an `on` on a
  host that is already running): the plane's result would have to say
  so, which is a wire change of the plane link.
- The job and command state machines themselves (ADR 0008).
