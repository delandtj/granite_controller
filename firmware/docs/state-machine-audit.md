# Implicit state machines in the firmware (audit, 2026-12-27)

Places where a state was spread over bools, Options, timestamps and
if-chains. Three read-only passes over granite-core, granite-fw, granite-sim,
plane-logic, plane-fd and web/app.js.

**Built on 2026-12-27**: every item below, on branch sm-integration. The item
texts describe the code *before* that. First bench run the
same day, see below.
Diagrams of all of them: docs/state-machines/README.md.

| Item | Now lives in |
|---|---|
| P1 | plane-logic `unit_link.rs` |
| P2 | plane-logic `outputs.rs` |
| P3 | plane-logic `sequencer.rs`, `Phase::WaitStagger` |
| P4 | plane-logic `update.rs`, `model.rs` (`RetryWindow`), `can_link.rs` (`ChipLink`) |
| C1, C2 | granite-core `plane/job.rs`, `jobs.rs`; ADR 0008, ADR 0009 |
| C3 | granite-core `plane/model.rs` (`Link`, `SlotReading`) |
| C4 | granite-core `rule_stage.rs` |
| C5 | granite-core `plane/config.rs`, `modbus_map.rs` |
| F1 | granite-core `confirm.rs`, used by firmware and simulator |
| F2, F3 | granite-core `switch/window.rs`, `switch/reach.rs` |
| F4, F5 | granite-core `acks.rs`, `deadman.rs` |
| F6 | granite-core `probation.rs`, `servers.rs`, `session.rs` |

## Bench, 2026-12-27

Controller granite-b52b8f and core 00420047, 4 units, 8 modules, no load:

- on, cycle and force_off on all 8 nodes: done. off during a cycle:
  `failed: conflict` on all 8, and the cycle still ends on. force_off during
  a cycle (nodes 1, 4, 6): stays off. Plain off (node 3): done.
- No unit reset and no core restart in those minutes.
- Update over the network: an image confirms itself after a login. Before
  ba7087d it never did with MQTT off, and was rolled back after 10 minutes.
- The controller dropped 3 of the test's https connections. Not explained;
  likely its limit of 2 open sockets (not new) with a browser open as well.

## Still to try on the bench

- Unit reset with the first slot off and the second on: no `pgd_lost`, no
  retry on the second.
- `force_off` on a loaded slot: PGD has to be low within 3 s of the cut, else
  the verb ends failed. Check with the slowest rail.
- Interrupt the MCP2518FD's supply: the plane is back in about 1 s.
- A bad `net` change with the cable out has to revert by itself.
- Auto-confirm on a new broker while the old one reconnects.
- Block switch: address change followed and undone, session expiry.
- A second `ota` during a pull. Stack margin of the config-watch thread.

## Behaviour that changed on purpose

- An off verb on a node in a cycle's off phase or waiting in a stagger ends
  `failed: conflict`; before, it said done and the node came back on.
- A rule's off verb that is refused, or accepted and then ends failed, is
  asked for again every 5 s while the condition holds. A rule is never turned
  away because too many commands run.
- A unit gone for more than 3 s during a cycle or stagger leaves its slot off
  and the verb failed; before, the rail came up when the unit returned.
- Modbus result: latched, link lost, timed out and "n of m failed" read 4
  (failed); before 3 (refused).
- Staging a second section extends the one shared deadline, `net` included.

## Found while building, not fixed

- An `on` accepted while an `off` or `force_off` still watches the rail can be
  cut by that older job.
- `net` and a switch section timing out together: the controller restarts
  before the switch is put back.
- The dispatcher pushes its whole configuration copy: a `config_set` within
  about 50 ms of another change can overwrite it.
- A failed flash write of `nodes`, `rules` or `sys` is still answered `saved`.
- Over HTTP every section but `net` gets a 300 s window, docs/mqtt.md says
  `t_confirm_s`.

## The audit

Evidence: **R** = traced by the audit and read again by a second reader,
**T** = traced once in the source, **S** = suspected. Nothing was reproduced
on hardware or in a test: write the failing test first.

House style to copy: `UpdateStage` + `step()` (granite-core
`plane/update.rs`), `Phase` + `step_slot` (plane-logic `sequencer.rs`), and
ADR 0008: a pure `step(state, event) -> (state, actions)`, host-tested, with
the caller doing the I/O.

## Plane core (plane-logic)

### P1. Unit expander: configured, suspect, reset again

`Channel { state, naks, needs_config }` (discovery.rs), check times and
PRESENT / LOST / EXPANDER_OK bits; expander_watch.rs, poll.rs.

- **R** A reset on a unit with its first slot off and its second slot on:
  `poll_slot` of the first slot re-configures the part, which installs a
  fresh `Expander` with all inputs 0, and `poll_unit` then goes on to the
  second slot with those zeros. That reads as power good lost: a `PgdLost`
  event and one retry counted against a healthy slot. With the default limit
  of 3 in 60 s, the fourth such reset switches the healthy slot off.
- **R** A part that is at its defaults again right after the repair is only
  logged. The off slot stays on until the next check, up to about 1 s.
- **T** `configure_unit` failing counts no NAK, so a unit that resets and then
  dies stays PRESENT with old values.
- **R** One bad read of the configuration ends a running sequence as failed,
  before the second read that would have shown it was only a bad read. A power
  cycle in its off phase then leaves the node off.

`UnitLink { Absent, Configuring{tries, next}, Ready{next_check}, Suspect,
Relapsed{next}, Lost{next}, Stuck{next} }`. Only `Ready` is polled, and
leaving `Ready` drops the samples. Size M; expander_reset.rs has 8 tests, none
looks at the neighbour slot.

### P2. Output lines: wanted against accepted

`intended`, `Expander.latch`, `sequences[].press`; sequencer.rs `drive`,
`set_slot_off`.

- **R** The OFF write of a cut can fail and the callers ignore it:
  `escalate_off` and `ConfirmDark` go to `CutRail` and end Ok whatever
  `set_slot_off` returned. (The controller has its own cut behind `force_off`.)
- **T** Intent is saved as off, and nothing writes the OFF line again; only
  LCLR and U_OFF are driven from state on every tick. The ID-fault cut and the
  retry-limit cut have the same hole.
- **T** A failed release of a button leaves the line driven.

One pure `wanted_latch(unit)` and one reconcile per tick. Size M. The
simulator needs a "fail the next write" knob.

### P3. Stagger owns slots without saying so

**R** `slot_guard` looks at `sequences` only, not at `stagger.remaining`. An
`off` for a slot waiting its turn in `on_all` is accepted, and the stagger
then switches it on. A `WaitStagger` phase per slot makes it a conflict. Size S.

### P4. Smaller

- `Update` (update.rs): `begin` during probation erases the image a rollback
  needs. **T**, not reachable until there is a plane bootloader; fix before.
  `Running{Confirmed, Probation, RolledBack}` x `Transfer{..}`.
- MCP2518FD link (plane-fd `link_mcp.rs`): initialised once, no way back.
  **S** a brown-out of the chip leaves the plane deaf. `Down{retry_at} | Up`.
- Retry window (model.rs): 0 means none; re-enabling after a trip keeps the
  old count. **T** `Clean | Counting{since, n} | Tripped`.

## Controller logic (granite-core)

### C1. Plane jobs: ADR 0008

Already designed there, status proposed. New sequences it has to cover:

- **R** `off` during the 5 s off phase of a `cycle`: `rail_already_off`
  (plane/client.rs) sees the rail down, does not look for a running job, and
  answers `done`. The cycle then switches the node on.
- **T** A plane that reboots too quickly to count as lost, with an accepted
  write: the job hangs until its deadline, about 200 s for `off`.
- **T** Plane lost during the hold of a cycle without a front panel:
  `fail_jobs_of` does not look at `hold_until_ms`.
- **T** `rail_cut` is true once the cut is queued, even if never sent.
- **T** More than 64 pending commands: the oldest is dropped and its node
  shows "running" until its next command.

### C2. "on: failed: failed" hides its reason

`{outcome}: {code}`, and both are `failed`. Most likely meaning with power on
and host unknown: rail up, PWR pressed, host LED never lit. The plane reports
that (`NO_LED_AFTER_CYCLE`), and the controller never ties it to the job. An
`on` that fails on a tripped slot is not looked at for the latch either
(`step_finished`, only on Ok). **T** Needs a code such as `no_host_light`, so
an addition to ADR 0009.

### C3. Presence and slot readings

`present`, `lost`, `info_due`, `summary_ms`, `retry_limit`. **T** `forget()`
keeps `summary_ms`, so after a plane returns verbs are refused as "not
present" for up to 1 s; `retry_limit` survives too.
`Link{NeverSeen, Present, Lost, Forgotten}`,
`SlotReading{Unread, Read{at, status}}`. Size M.

### C4. Rules

`since_ms`, `armed`, `last_value` (rules.rs). **T** A safety `force_off` that
is refused is logged and not tried again until the rule re-arms.
`Armed | Holding{since} | Fired`. Whether a refused action keeps the rule
armed is a decision for the user. Size S.

### C5. Smaller

- Config push to planes (plane/config.rs): `ConfigRefused` cannot be reached.
  **T**, only the simulator uses it today.
- `modbus_map::of_reply` decides on the reply text. Match on `Outcome` and
  `Code`. **T**

## Controller firmware (granite-fw)

### F1. Commit-confirm of a configuration change

Spread over `Staged` (api_impl.rs), `Confirm` (net.rs), the NVS stage slot and
`push_pending` (main.rs). All **T**:

- Two deadlines: stage `net`, then `mqtt` later. The page shows the second,
  the network thread restarts at the first.
- `confirm()` answers "confirmed" when the flash write failed; the next boot
  has the old configuration.
- A reconnect of the *old* broker session can auto-confirm the new, untested
  broker.

`Idle | Staged{sections, deadline, generation} | Promoting |
Restoring{sections, why}`, one owner of the deadline, in granite-core, used by
the firmware and the simulator. Size L.

### F2. Block switch confirm window

`snapshot`, `applied` (switch/mod.rs). All **T**: staging twice makes a revert
go back to the first unconfirmed change; drift enforcement and the `save` verb
write an unconfirmed change to the switch's flash; a failed save counts as
confirmed. `Clean | Unconfirmed{baseline, desired} | SaveFailed | Reverting`.
Size M.

### F3. Block switch reachability

`reachable`, `mismatch`, `fw_unknown`, `fails`, `retry_at_ms`. All **T**: a
switch dead since boot raises no fault; disabling the switch raises
"unreachable". `Off | Probing | Ready | ReadOnly{why} | WrongUnit |
Unreachable{retry_at}`, with the fault bits derived from it. Size M.

### F4. MQTT acks

`Pending { reply: Option, job: Option }` (mqtt.rs). **T** A job that finishes
before its "accepted" reply is handled is missed: the ack says "did not finish
in time" for a command that succeeded. modbus.rs already handles this order.
`AwaitReply{early_end} | AwaitCompletion{job} | Done`. Size S.

### F5. Static address dead-man

`deadman_fired`, `last_alive_ms` (net.rs). **T** It works once per boot, and a
cable out for longer than the limit makes one failed ping enough to fire.
`Disarmed{why} | Armed{alive_at} | Fired`. Size S.

### F6. Smaller

- OTA probation: five flags and `STATE`. No bug found.
  `Confirmed | Probation{deadline} | Failed`. The slots have an explicit
  `SlotState` since 2026-12-27.
- HTTP server: a failed resume is not tried again. **T**
- MQTT session: a dropped `Connected` leaves the worker offline. **S**

## Page (web/app.js)

- Fixed 2026-12-27: node table rebuilt under an open menu; the 4 s timer of an
  "ok" banner hid a newer message; Firmware tab without live state.
- Fixed 2026-12-27: a staged change has a bar of its own, driven by
  `status.staged` only, so it cannot overwrite an error or outlive the change.
- Fixed 2026-12-27: a form with unsaved edits is `dirty` and only its own save
  or reload refills it.

## Not state machines, leave alone

`Node::derive`, `plane_faults`, `status_flags`, `IntendedOff`, `HeapWatch`,
`AuthState`, `dispatch.rs`, `switch/plan.rs`, `modbus_server.rs`, the sense
loop and LED priorities in main.rs, `identity.rs`, `console.rs`,
`drivers/{ina,idadc,mux}.rs`, form validation in app.js.
