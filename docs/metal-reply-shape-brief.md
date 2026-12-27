# Brief: adapt the Granite driver to the typed command outcome

For the maintainer of `my_provider_compute_metal` and the agent doing
the work there. Written 2026-12-04 from the Granite side, against
provider `development` 64d1311 and Granite ADR 0009
(`firmware/docs/adr/0009-typed-command-outcome.md` in the granite
repository). Line numbers are those of 64d1311.

**State of the other side: ADR 0009 is proposed, not built.** Do this
work when a firmware with it exists, or now behind the fallback of
section 2, which is what makes it safe to merge early. Nothing here
changes the provider's RPC or its oschema.

## 1. What changes on the controller

Additive, `/api/v1`, payload version still `1`:

| Where | New | Values |
|---|---|---|
| submit reply, `GET /api/v1/jobs/<id>`, a node's `last_job` | `outcome` | `accepted`, `done`, `refused`, `failed`, `absent`, `link_lost`, `timed_out` |
| same | `code` (optional) | `already`, `hard_cut`, `intent_cleared`, `not_present`, `plane_not_present`, `unit_not_present`, `none_present`, `bad_target`, `no_front_panel`, `bad_argument`, `conflict`, `busy`, `refused`, `failed`, `latched`, `no_host_light` (since 2026-12-27) |
| same | `latch` (only with `code: latched`) | `tripped`, `power_limit`, `unit_latched_off` |
| `GET /id` | `boot` | eight hex digits, new at every controller start |
| a node in `GET /api/v1/nodes` | `intended_off` (only when true) | the controller will cut this node again after a power loss |
| command ids | `api-<boot>-<n>` instead of `api-<n>` | `api-7f3a91c2-9` |

Unchanged: `ok`, `result`, `error`, `job`, `hard_cut`, `rail_cut`, every
HTTP status (a refusal is still 400), every route.

`result` and `error` stay, with today's wording, and are from now on
for people. Decide on `outcome` and `code`.

## 2. The rule that keeps old controllers working

Controllers in the field will run firmware without these fields for a
while. Every parse therefore goes:

1. `outcome` present: use `outcome`, `code`, `latch`. Do not look at
   the text.
2. `outcome` absent: today's text parsing, unchanged.

Keep the text parser as the fallback, in one function, marked as the
path for firmware before ADR 0009. Do not mix the two (no "use the
code, but also check the text").

An unknown `outcome` is `Outcome::Unknown`. An unknown `code` is "no
code". Neither is an error: the controller may add values.

## 3. Changes in `crates/my_granite_pdu_lib`

### 3.1 `src/model.rs`

- `Identity` (line 5): add `#[serde(default)] pub boot: String`. Empty
  means an older firmware.
- `LastJob` (line 33): add `outcome: Option<String>`,
  `code: Option<String>`, `latch: Option<String>`, all
  `#[serde(default)]`.
- `Node` (line 51): add `#[serde(default)] pub intended_off: bool`.
- New `JobRecord` for `GET /api/v1/jobs/<id>`: `id`, `state`
  (`pending` / `done`), `verb`, `job`, `ok: Option<bool>`,
  `result`, `error`, `outcome`, `code`, `latch`, `hard_cut: bool`,
  `rail_cut: bool`, all defaulted.
- `Outcome` (line 191): the variants stay; two get more precise.
  - `Done { hard_cut: bool }` gains `already: bool` (`code: already`:
    nothing was written, the node was there already).
  - `Latched(String)` now holds the `latch` value. Note the spelling:
    the typed field says `power_limit`, the old text said
    `power_limit_tripped`. Normalise the old one to the new in the
    fallback so callers see one spelling.
- Replace `Outcome::of_result(result, faults)` (line 215) by:

  ```rust
  /// How a finished command ended. `outcome`/`code`/`latch` when the
  /// controller sends them (ADR 0009), else its text.
  pub fn of_end(outcome: Option<&str>, code: Option<&str>, latch: Option<&str>,
                text: Option<&str>, hard_cut: bool, faults: &[String]) -> Outcome
  ```

  | `outcome` | `code` | Result |
  |---|---|---|
  | `done` | none | `Done { hard_cut, already: false }` |
  | `done` | `already` | `Done { hard_cut: false, already: true }` |
  | `done` | `hard_cut` | `Done { hard_cut: true, already: false }` |
  | `done` | `intent_cleared` | `Absent("not present; its intended-off entry was cleared")` |
  | `failed` | `latched` | `Latched(latch)` |
  | `failed` | any other, or none | `Failed { code, faults }` (`code` empty when none) |
  | `absent` | any | `Absent(code)` |
  | `link_lost`, `timed_out` | | `Unknown { why: outcome, .. }` |
  | `accepted`, `refused` | | never on a finished command: `Unknown` |
  | absent field | | the old `of_result(text, faults)`, kept as a private `of_text` |

  `is_on_flagged` (line 249) is unchanged: `failed` with `cross_check`
  in the node's faults still means "on, flagged".

### 3.2 `src/error.rs`

`GraniteError::Refused(String)` carries only the sentence. Make it
`Refused { code: Option<String>, why: String }` (or add
`RefusedCode`), so the server can tell "no such outlet now"
(`not_present`, `plane_not_present`) from a request that is wrong
(`bad_target`, `bad_argument`, `no_front_panel`). Keep the `Display`
text as it is.

### 3.3 `src/client.rs`

- `call` (line 142, the `400` arm): read `code` next to `error` from
  the body and put both in `Refused`.
- `submit` (line 197): the private `R` gains `outcome` and `code`.
  - `outcome: refused`, or no `outcome` and `ok: false`: `Refused`, as
    now.
  - `outcome: done` on a submit (today's only case: `intent_cleared`):
    the command has ended and has no job. Return it as finished instead
    of polling. Today such a reply is polled until the node is found
    missing from the list; the result is the same `Absent`, but only
    by accident.
  - `outcome: accepted`, or no `outcome` and `ok: true`: `Submitted`.
- `id_number` (line 59) takes the number after the last `-`. That still
  yields `n` for `api-<boot>-<n>`, but `n` is only comparable inside
  one boot. Add `id_boot(id) -> Option<&str>` (the middle part, when
  the id has three parts) and change the "a later job replaced it"
  test in `run_many` (line 363):
  - both ids have a boot and they differ: the controller restarted;
    end with `Unknown { why: "the controller restarted while the job
    ran", .. }` and the node's `power` and `host`;
  - same boot, or no boot (older firmware): compare `n` as now.
- Where `run_many` finishes a job (line 350): call `Outcome::of_end`
  with the `last_job`'s `outcome`, `code`, `latch`, `result`. The
  `conflict` retry (line 352) keeps working: it matches
  `Failed { code == "conflict" }`, which both paths produce.

### 3.4 Recommended in the same change, not strictly parsing

- **Poll the command, not the node.** Add
  `job(&self, id) -> Result<Option<JobRecord>, GraniteError>` for
  `GET /api/v1/jobs/<id>` (404 = `None`: forgotten, or the controller
  restarted) and use it in `run_many` to learn the end; fall back to
  `last_job` only on `None`. A node's `last_job` can be replaced by a
  job the controller starts itself; the jobs route cannot. The route
  exists since firmware of 2026-12-02 and does not depend on ADR 0009.
- **Detect a restart by `boot`.** Read `/id` once before submitting
  and again when a poll fails or answers 404; a different `boot` means
  restarted. With an empty `boot` (older firmware) fall back to
  `uptime_s` going down. The spec
  (`docs/my_provider_compute_metal_specs/10_provider/06_granite.md:101`)
  describes this and no code does it today.

## 4. Changes in `crates/my_provider_compute_metal_server/src/pdu.rs`

- `granite_err` (line 516): map by code.
  - `Refused` with `not_present`, `plane_not_present`,
    `unit_not_present`: the outlet does not exist right now. Report it
    the way a missing outlet of any PDU is reported, not as invalid
    parameters.
  - other `Refused`: `invalid_params`, as now.
- `granite_end` (line 64): no change in logic. A `Done { already:
  true }` is success; pass `already` on wherever the caller can show
  "nothing changed" (the scan's outlet result is the obvious place).
- `granite_word` (line 302) maps the outlet state and is not touched by
  this brief. `intended_off` is new information next to it: an outlet
  with it set stays dark after a power loss until someone asks for it
  on. Carry it to the outlet read model if the page should show it;
  otherwise leave it in the library.
- Tests at line 1447 construct `Outcome::Done { hard_cut: false }`:
  add the new field.

## 5. Tests

- Unit tests in `model.rs` for `of_end`: one case per row of the table
  in 3.1, and the same cases through the text fallback, asserting that
  both paths give the same `Outcome` (with `power_limit_tripped`
  normalised to `power_limit`).
- `id_boot` / `id_number`: `api-9`, `api-7f3a91c2-9`, an id a client
  made up, an empty id.
- `crates/my_granite_pdu_test` against the simulator of the granite
  repository at a commit that has ADR 0009:
  `cargo run -p granite-sim -- serve --scenario granite-sim/scenarios/two-planes.toml`
  (https://127.0.0.1:8443, self-signed). Cover: on, off, cycle; a node
  that is not present (refused, `not_present`); `off` on a node that is
  already off (`already`); the scenario `hot-and-hung.toml`; a restart
  of the simulator between submit and poll (new `boot`, the old id
  answers 404).
- Run the same test crate once against a simulator from before
  ADR 0009 (granite master 79c02c9): everything must pass through the
  fallback.

## 6. Do not

- Do not drop the text fallback until every controller the provider
  manages has the new firmware.
- Do not parse `result` or `error` once `outcome` is present, and do
  not show `code` to people in place of the sentence.
- Do not use `?wait=1`, do not send more than one request at a time to
  a controller, do not key anything on the `job` number.
- Do not treat HTTP 400 as "bad request": it is still how a refusal
  arrives. `outcome: refused` plus `code` says which kind.
- Do not retry on `latched`. Report it; an operator clears it.

## 7. Done when

- With a firmware that has ADR 0009, no code path reads `result` or
  `error` to decide anything (grep for the string literals
  `"rail cut, no shutdown"`, `"slot latched:"`, `"failed:"`,
  `"absent:"`: they appear only in the fallback function and its
  tests).
- With a firmware from before it, behaviour is what it is today.
- The test crate passes against both simulators.

Reference, in the granite repository: ADR 0009; the concept model in
`ontology/granite.md` (Command, Job, Outcome) and `ontology/bridge.md`
(the outcome map and the list of gaps this closes).
