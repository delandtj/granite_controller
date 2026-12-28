# Firmware state machines

Drawn from the code on master at bba973c (2026-12-28). Why each one exists and
what it fixed: [the audit](../../firmware/docs/state-machine-audit.md); jobs
and commands: [ADR 0008](../../firmware/docs/adr/0008-jobs-as-state-machines.md).

Blue is the plane core, green the controller, red a state that needs
attention. A black dot is an entry, a dashed arrow comes from every state.
After changing a step function, change its list in `render.py` and run it.

`Phase`, the slot action, existed before 2026-12-27 and gained `WaitStagger`
that day. The others were made explicit then, out of flags and timestamps.
Not drawn: the output lines (`plane-logic/src/outputs.rs`), which are
computed from the state on every tick, and `UpdateStage`
(`granite-core/src/plane/update.rs`), which is older.

## Plane core

### Unit board
Only a unit in Ready, or in Suspect with its configuration read back, is polled.

![UnitLink](plane-unit-link.svg)

### Slot action
Also ends in Failed: an abort, an ID fault, and a lost unit configuration while
the action waits for a light or holds a button.

![Phase](plane-slot-sequence.svg)

### Retry window
![RetryWindow](plane-retry-window.svg)

### CAN chip
![ChipLink](plane-can-chip.svg)

### Firmware update
Two machines: the image coming in, and the image that runs. Nothing is
received on probation, because the slot then holds the image to go back to.

![Transfer](plane-update-transfer.svg)
![Running](plane-update-running.svg)

## Controller: planes, commands and rules

### Plane and slot
![Link](ctrl-plane-link.svg)
![SlotReading](ctrl-slot-reading.svg)

### Job and command
![JobState](ctrl-job.svg)
![CommandState](ctrl-command.svg)

### Rule
![RuleStage](ctrl-rule.svg)

### Configuration push to a plane
![Push](ctrl-config-push.svg)

## Controller: configuration, network and services

### Commit-confirm
One per section, with one shared deadline. "Stored" means no entry.

![Stage](ctrl-commit-confirm.svg)

### Block switch
Beside the link, wrong unit, unsupported model and unreadable page are kept
apart; each of them stops writes.

![Window](ctrl-switch-window.svg)
![Link](ctrl-switch-reach.svg)

### MQTT
![AckStage](ctrl-mqtt-ack.svg)
![Stage](ctrl-mqtt-session.svg)

### Static address dead-man
![DeadMan](ctrl-deadman.svg)

### Controller image on probation
![Image](ctrl-ota-probation.svg)

### Web servers
![Servers](ctrl-web-servers.svg)
