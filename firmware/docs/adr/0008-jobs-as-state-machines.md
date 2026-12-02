# ADR 0008: Plane jobs and commands as explicit state machines

Status: proposed, 2026-12-02. Not scheduled; replaces the stopgaps of
the same date (below) when it is built.

## Context

A verb travels through three stores, each with its own lifetime and its
own idea of where the verb is:

- **Plane level**, `Job` in `PlaneClient.jobs` (`plane/client.rs`). The
  verb's stages (`stages: Vec<Vec<Step>>`) and an index into them. The
  position *inside* a stage is a set of independent fields:
  `outstanding`, `hold_until_ms: Option`, `watch: Option<StageWatch>`,
  `latched: Option`, `rail_cut`, `code`. Which combinations are legal is
  not in the types; `start_stage`, `check_stage_watches`,
  `expire_stage_watches`, `expire_jobs` and `finish_job` each test the
  fields their own way. A job that ends leaves the list and becomes a
  `FinishedJob` in a queue.
- **Command level**, `PendingJob` in `JobLog.pending` (`jobs.rs`). One
  entry per command with its job ids and a growing `finished` list;
  "complete" is derived (`finished.len() >= jobs.len()`). The entry is
  removed when the last job reports.
- **Per node**, `JobLog.last`. A copy of the latest job on each node,
  mutated in place as jobs report.

Jobs the client submits by itself (the intended-OFF re-apply,
`plane/client.rs` `after_status`) have no command at all; `finish`
recognises them by the absence of a pending entry.

The consequences seen so far:

- A re-apply finishing on a node patched the caller's `last_job`: the
  caller's command id next to the re-apply's job number and outcome
  (reported by the metal provider integration, 2026-12-02).
- A finished command existed nowhere, so there was nothing to answer
  "how did command X end"; `GET /api/v1/jobs/<id>` needed a separate
  ring of finished commands.

Stopgaps built on 2026-12-02 (keep until this ADR is built):

- `JobLog::finish` only finishes a node's record in place when the
  record belongs to the same command id, writes a fresh record for any
  other job, and leaves another command's running record alone.
- `JobLog.done`, a ring of the last `MAX_DONE` (16) finished commands,
  and `JobRecord`, copied into `Observed.jobs` (not serialised) for
  `GET /api/v1/jobs/<id>`.

## Decision

Every job and every command is one value with one explicit state, owned
by one table, advanced only by a pure transition function. Every other
view (the node's `last_job`, the jobs route, acks, events) is derived
from those tables, never mutated alongside them.

## Components

### 1. Job state machine (`granite-core::plane`)

```rust
enum JobState {
    /// Writes of stage `stage` are on the wire; `outstanding` have no
    /// final result yet.
    Sending { stage: usize, outstanding: usize },
    /// The stage waits out its own delay before it goes out.
    Holding { stage: usize, until_ms: u64 },
    /// The stage waits for the slot to say whether it is needed
    /// (StageCondition::RailStillUp, HostStillDrawing).
    Watching { stage: usize, watch: StageWatch },
    /// The rail-on stage is done; the first SUMMARY newer than `since`
    /// decides between ok and a latch (StageCondition::SlotUnlatched).
    CheckingLatch { since_ms: u64 },
    /// Final. Never left.
    Done(JobEnd),
}

struct JobEnd {
    outcome: JobOutcome,
    code: Option<ResultCode>,
    rail_cut: bool,
    latched: Option<SlotLatch>,
    at_ms: u64,
}
```

`code` (the worst result so far) and `rail_cut` that are needed before
the end live in the variant that produces them, not in the `Job`.

### 2. Transition function

```rust
fn step(job: &JobSpec, state: JobState, event: JobEvent)
    -> (JobState, Vec<JobAction>)
```

- `JobSpec` is the immutable part: id, command, stages, submitted and
  deadline times, origin (component 3).
- `JobEvent`: `WriteResult { code }`, `Summary { slot status, LED,
  watts, at_ms }`, `Tick { now_ms }`, `PlaneLost`, `NodeAbsent`.
- `JobAction`: `SendStage(n)`, `Cut` (the controller's own rail cut),
  `Finish`.
- Pure: no link, no clock, no allocation beyond the action list.
  `PlaneClient` feeds it events and performs its actions; it keeps no
  per-job flags of its own.
- The deadline is one rule in `step`: `Tick` past `deadline_ms` in any
  non-`Done` state goes to `Done(timed_out)`.
- `Done` absorbs every event (returns itself, no actions).

### 3. Command table (`granite-core::jobs`)

```rust
struct CommandRecord {
    id: String,              // the caller's id, or generated (below)
    origin: Origin,          // Client | Reapply | BootPolicy | Rule
    verb: CommandKind,
    target: Target,
    nodes: Vec<NodeId>,
    jobs: Vec<JobId>,
    submitted_ms: u64,
    state: CommandState,     // Pending | Done(CommandEnd)
}
```

- Every plane job belongs to exactly one command. Jobs the controller
  starts itself get a command with a generated id
  (`reapply-<n>`, `boot-<n>`, `rule-<n>`) and their `origin`; there is
  no job without a command.
- `CommandState::Done` is entered when the last of its jobs is `Done`;
  `CommandEnd` holds the group outcome, failure count, text,
  `hard_cut`, `rail_cut` (today's `group_outcome` and text rules,
  unchanged).
- The table is a bounded ring: running commands are never evicted;
  finished ones are evicted oldest first past a fixed count (16 now).
  When the ring is full of running commands, submit refuses with
  `busy` instead of dropping one.
- Not persisted. After a controller reboot the table is empty; job
  numbers restart.

### 4. Derived views

- **Ack and event**: produced once, on the `Pending -> Done` transition
  of a command, from its `CommandEnd`. Commands with `origin != Client`
  produce events but no ack.
- **`last_job` of a node**: the newest command in the table whose
  `nodes` contains the node, rendered as today's `LastJob` (plus
  `origin`). Not stored separately.
- **`GET /api/v1/jobs/<id>`**: the command by id, rendered as today's
  `JobRecord`; 404 when not in the table.
- **`has_job_for(node)`** (re-apply guard, busy flag): a running
  command whose `nodes` contains the node.

### 5. Wire compatibility

The HTTP, MQTT and Modbus payloads stay as they are after the
2026-12-02 stopgaps: `Reply`, `LastJob`, `JobRecord`, `action_done` /
`action_failed`. Additions only: `origin` on `LastJob` and
`JobRecord`.

## Verification

- `step` is tested exhaustively per verb: every stage list from
  `NodeCommand::stages`, every condition, every event in every state,
  including events arriving in `Done` and after the deadline.
- The existing `plane::client` and `jobs` tests stay and must pass
  unchanged (apart from `origin` appearing); they are the regression
  net for the bench fixes (expander watch, `powered_while_off`,
  re-apply).
- The `granite-sim` scenarios (`two-planes`, `hot-and-hung`,
  `crashed`) run to the end with the same acks and events as before.

## Out of scope

- Persisting commands across a controller reboot.
- Queuing a second verb behind a busy node (today `failed: conflict`
  stays).
- Changing the plane link protocol or the plane's own sequencing.
