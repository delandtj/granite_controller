# ADR 0011: Bootloader and signed updates for the plane core

**Status**: Proposed
**Date**: 2026-12-31

Applies to the STM32G0B1CEU6 core (core C13, `g0b1` set). Replaces, for that
core, the flash layout, the swap and the integrity rule of ADR 0002 (decisions
1, 2 and 9). STM32G070 cores get no bootloader and stay on SWD.

Related: 0003 (link, FW records), 0004 decision 8 (updates come from the
controller), 0010 (release number, security number, signing), hardware ADR
`docs/adr/0006-plane-link-can-fd.md`, `fab-archive/core-c13/README.md`.

---

## Context

A core in a sealed pod cannot be reached with a cable. Whatever update path it
leaves the bench with is the only one it will have, and the bootloader itself
can never be replaced. So the bootloader has to be small in what it does, and
right the first time.

What exists, read from the code at 55a4705:

| Part | State |
|---|---|
| FW records 0x90-0x94 (`granite-proto/src/fw.rs`) | done |
| Core state machine: transfer, probation 120 s (`plane-logic/src/update.rs`) | done, host-tested, against a trait |
| Controller run: begin, send, commit, reboot, confirm (`granite-core/src/plane/update.rs`) | done, host-tested; nothing in `granite-fw` starts it |
| Flash side of the core (`plane-fd/src/update_store.rs`) | a stub that refuses everything |
| Bootloader, signature, image format, a place for the core image on the controller | do not exist |

ADR 0002 planned for 128 KB: embassy-boot, one place where the application
runs, and a swap page by page. The new chip changes the numbers:

- 512 KB flash in two banks of 256 KB, always dual-bank, 2 KB pages, 144 KB
  RAM (RM0444). One bank can be written while code runs from the other.
- Page erase 22 ms typical, 40 ms max; page program 22 / 37 ms (datasheet
  table 48).
- The application is 58.5 KB today (G070 build; about 61 KB on the G0B1).

Constraints from the rest of the system:

- **A crash in a button press must release the button within about 0.6 s**
  (ADR 0002 decision 3). That covers watchdog plus boot, so an ordinary boot
  may not do anything slow.
- **The watchdog runs at 500 ms** and cannot be stopped once started.
- Expanders hold their outputs through a core reset, so nodes keep their state
  during an update.

Measured or looked up for this ADR:

| Signature check on a Cortex-M0+ | Code | Time |
|---|---|---|
| ECDSA P-256 + SHA-256, Rust `p256` 0.14, `opt-level = "z"` | 33 KB (built 2026-12-31) | not measured |
| the same at `opt-level = 3` | 48 KB (built) | not measured |
| Ed25519, `ed25519-dalek` 3.0, `"z"` | 47 KB (built) | not measured |
| P-256 in C, `p256-m` | about 3 KB (its README) | 2.0 s at 48 MHz, Cortex-M0 (its README) |

So a check takes seconds. It fits in an update; it does not fit in every boot.

---

## Decision

1. **Two slots, no swap.** The application is linked twice, once for slot A and
   once for slot B. The running one is never touched; an update goes into the
   other. Switching is one small record in flash and a jump.
2. **The bootloader checks the signature, once per update**: before the first
   start of a new image. A confirmed image gets only a CRC-32 at boot.
3. **One header in front of each image**, signed, with everything needed to
   judge it: target board, slot, version, commit, security number, size, hash.
4. **ECDSA P-256**, the scheme the controller already uses.
5. **Two public keys in the bootloader**: the working key and a spare one whose
   private half stays offline. Losing or replacing the working key then does
   not strand sealed cores.
6. **Probation as in ADR 0002**: 120 s, confirmed by the controller over the
   link. Any reset before the confirm returns to the old image.
7. **The bootloader does not talk on the link.** It only chooses, checks and
   jumps.
8. **The controller stores the core image in a flash partition of its own**, so
   a core can be updated without a new controller image. This changes the
   controller's partition table, which must happen before a controller is sealed.

---

## Architecture Overview

### Flash layout (2 KB pages)

| Address | Size | Region | Written by |
|---|---|---|---|
| 0x08000000 | 64 KB | BOOT: `plane-boot`, both public keys | SWD only, write-protected |
| 0x08010000 | 192 KB | SLOT A (rest of bank 1) | application running from B, or SWD |
| 0x08040000 | 192 KB | SLOT B (start of bank 2) | application running from A |
| 0x08070000 | 2 x 2 KB | STATE: which slot runs | bootloader and application |
| 0x08071000 | 2 x 2 KB | CONFIG: plane config, two copies | application |
| 0x08072000 | 56 KB | free | |

A slot holds a 256-byte header, then the vector table (the M0+ wants it on a
256-byte boundary), then the code. 192 KB is three times today's image.

### Component Breakdown

1. **Image header** (`granite-proto`, new module; no_std, shared by all sides)

   | Field | Bytes | Use |
   |---|---|---|
   | magic, header version | 8 | a core image, never a controller image |
   | boards | 4 | bitmap; the bootloader has its own bit built in |
   | load address | 4 | says slot A or B |
   | payload size | 4 | |
   | release number, link format | 4 | ADR 0010 |
   | commit | 4 | |
   | security number | 4 | ADR 0010 decision 6 |
   | payload CRC-32 | 4 | the check at every boot |
   | payload SHA-256 | 32 | covered by the signature |
   | reserved, zero | 124 | |
   | signature r, s | 64 | over the 192 bytes before it |

   There is no key id: the bootloader tries the working key, then the spare.

2. **State log** (`plane-logic`, new module `boot`; no hardware)
   - Fixed 16-byte records with a sequence number and CRC, appended; the newest
     valid one counts. Two pages, the second is erased only after the first is
     superseded, so there is always a valid record.
   - Each record holds the confirmed slot, the security floor and one state:

   | State | Written by | What the next boot does |
   |---|---|---|
   | none (blank pages) | | starts slot A if it looks valid: a board fresh from SWD |
   | `Confirmed` | application, on FW confirm | CRC of that slot, jump |
   | `Trial` | application, on FW commit | full check of the other slot; good: write `Started`, jump. Bad: write `Refused`, start the confirmed one |
   | `Started` | bootloader | the trial ended without a confirm: write `RolledBack`, start the confirmed one |
   | `Refused`, `RolledBack` | bootloader | as `Confirmed`; reported in INFO 0x0A |

   - `Started` is written **before** the jump. An image that hangs at once is
     therefore never tried twice.

3. **`plane-boot`** (`firmware/plane-boot`, new crate, thumbv6m)
   - Order: start the watchdog, read STATE, decide (component 2), check, set
     VTOR and stack, jump. HSI clock, no interrupts except one timer.
   - It leaves the reset cause (RCC_CSR), the TAMP registers and all pins alone:
     the application reads them for its intended state.
   - Full check: magic, header version, board bit, load address, size inside the
     slot, security number not below the floor, signature, SHA-256. The PLL is
     switched on for this check only, and switched off again.
   - The check blocks for seconds, so a timer interrupt feeds the watchdog for
     at most 20 s. In every other path nothing feeds it.
   - A confirmed slot whose CRC is wrong: start the other slot if it passes the
     full check. If neither does: blink the LED and wait for SWD.
   - **NMI handler.** A power cut while flash is being written can leave a
     double word with an ECC error, and reading it raises an NMI. The handler
     clears the flag and marks the read as invalid, so the record or slot counts
     as bad instead of hanging the core. The application needs the same for
     CONFIG; it has none today.

4. **Flash side in the application** (`plane-fd/src/update_store.rs`,
   `update.rs`)
   - Implements `UpdateStore` for "the slot I am not running from".
   - **Erase one page per tick.** `Update::receive` erases the whole slot in one
     call today. For 61 KB that is 31 pages, 0.7 s typical and 1.2 s at most:
     more than the watchdog allows. The wire state "erasing" and the
     controller's handling of it exist already.
   - The header is checked as soon as the first 256 bytes are in (board, slot,
     size, floor), so a wrong image fails at the start and not at the end. The
     signature is left to the bootloader.
   - Confirm writes `Confirmed` with the floor raised to the image's security
     number, never before (ADR 0010 component 5).

5. **Link additions** (`granite-proto`)
   - INFO gains the commit (ADR 0010), the running slot and the security floor.
     The controller needs the slot to pick the right half of the file.
   - Unknown tags are skipped, so the link format number stays the same.
   - FW records do not change: the header travels as the first 256 bytes.

6. **Core file and signing tool** (`firmware/tools`)
   - One release is one file: a small index, then the image for A and the image
     for B, each with its own signed header. About 125 KB today.
   - The tool builds both, checks that they come from the same clean commit,
     signs, and verifies its own output with the public keys.
   - The private key is read from outside the repository, never from it.

7. **Controller** (`granite-fw`, `granite-core`)
   - Partitions: `ota_0` 0x50000 and `ota_1` 0x3F0000, 0x3A0000 bytes each
     (0x3D0000 now; the image is about 2.0 MB), and `core_img` 0x790000,
     0x70000 bytes: room for two full slots.
   - Upload page and API for a core file: write to `core_img`, verify both
     signatures, compare boards, only then offer it.
   - An `ImageSource` that reads the half for the slot that is not running.
   - Starts by hand only; `auto` stays off. One core at a time, never while a
     node sequence runs, as the client already enforces.

8. **SWD and commissioning**
   - Order on a new board: `plane-boot`, slot A, then write protection on the
     BOOT pages (WRP option bytes), read back.
   - Development over SWD keeps working: flash slot A and erase STATE. Images
     put there by SWD need no signature, because physical access is full access
     (ADR 0001).
   - No readout protection: nothing in the core is secret, only public keys.

### An update, end to end

```
controller                      core, runs from A             bootloader
----------                      -----------------             ----------
file in core_img, verified
INFO: slot A, board, floor ---->
half for B: FW begin      ----> erase B, a page per tick
FW data ...               ----> write B; header checked early
FW commit                 ----> CRC-32, record Trial(B)
CTRL reboot               ----> intended state saved, reset --> full check of B
                                                                record Started(B)
                                runs from B, on probation  <--- jump
INFO: slot B, units as before
FW confirm                ----> record Confirmed(B), floor

no confirm in 120 s, or any reset before it ---------------->  record RolledBack
                                runs from A                <--- jump
```

---

## Alternatives Considered

### embassy-boot with a swap (ADR 0002)
- **The idea**: one place to run from; the bootloader exchanges the two images
  page by page.
- **Optimizes for**: one build per release and a bootloader others maintain.
- **Sharpest tradeoff**: the swap moves the whole region with the core down.
  For 192 KB: 96 pages, each erased and written twice, about 8 s and up to 15 s,
  and once more for a rollback. A power cut in the middle is the hard case.
- **Bets on**: flash being too scarce for two complete slots. At 512 KB it is not.

### The chip's own bank swap (`nSWAP_BANK`)
- **The idea**: an option bit exchanges the two banks, so one build runs from
  either.
- **Optimizes for**: one build and no copying.
- **Sharpest tradeoff**: the bootloader's bank moves too, so it must exist twice
  and be written during updates; and every update writes option bytes, the one
  place where a power cut can leave the chip unusable.
- **Bets on**: power never failing in that moment.

### Only the controller checks the signature (ADR 0002 decision 9)
- **The idea**: the core trusts the link and checks a CRC.
- **Optimizes for**: the smallest bootloader, about 8 KB.
- **Sharpest tradeoff**: whoever gets into one controller can put anything on
  its cores, for good: a sealed core cannot be restored with a cable.
- **Bets on**: the controller, which is on the network, never being broken into.

### A bootloader that can receive over CAN
- **The idea**: when both slots are bad, the controller can still send an image.
- **Optimizes for**: the last recovery without opening the tank.
- **Sharpest tradeoff**: a CAN driver, addressing and transfer in the one part
  that can never be fixed.
- **Bets on**: both slots going bad being likelier than a bug in that code.

---

## Consequences

### Positive
- The working image is never written during an update. Power may fail at any
  moment.
- The core is down for the check only, some seconds, and a rollback takes no
  copying.
- Core and controller can be updated separately, as ADR 0010 wants.

### Negative
- Two builds per release, and the bench has to run both.
- Our own bootloader instead of a known one. The decision logic is small and
  runs on the host, but it is ours to get right.
- Existing controllers need one USB flash for the new partition table.

### Risks
- **A confirmed image that cannot receive updates** ends updates for that core.
  Rule: no release without an update *from* it to a next build on the bench.
- **A signing key in the wrong hands.** The spare key does not help here: the
  bootloader keeps accepting the working key. See the questions below.
- **An erratum on option bytes** can lock early chip revisions (ES0548). Read
  the revision of the first boards before writing any.

---

## What an Expert Would Ask

**Q: What if the working key is stolen?**
A: Not solved for sealed cores. An attacker still has to get past the controller
first. Letting an image signed by the spare key switch the working key off would
solve it, at the price of one more thing that can go wrong in STATE. Not in the
first version; it cannot be added to sealed cores later.

**Q: A confirmed image starts to crash after a week. Then what?**
A: The watchdog restarts it every time, and the slots keep their state. The old
image is still in the other slot, unless a newer transfer has overwritten it.
Proposed (review ask 3): after five watchdog resets in a row, none reaching 60 s
of running, the bootloader starts the other slot if it passes the full check.
The count lives in RAM, which survives a reset.

**Q: Does the boot still fit in the 0.6 s for a held button?**
A: The CRC-32 over 61 KB with the chip's CRC unit should take in the order of
10 ms at 16 MHz. An estimate; measured on the first board. The slow check runs
only after a commanded reboot, which the controller does not send while a
sequence runs.

**Q: Why not check the signature at every boot?**
A: It would add seconds to a crash during a button press, and a motherboard
switches off after about 4 s. Whoever can write flash without the application
has a cable, and that is full access anyway.

**Q: The link is on, but two cores have the same address?**
A: Not new and not made worse: the serial number in INFO tells them apart, and
an update goes to one address at a time. A doubled address must be refused
before FW begin.

---

## Implementation Plan

### Decisions and what changing them later costs

Everything in the bootloader is final for a sealed core: the flash layout, the
header, the state records, the two public keys and the board bit. The rest can
change with an update.

- **Slots of 192 KB.** Alternative: 128 KB. Cost later: impossible once sealed.
- **Header of 256 bytes with 124 reserved.** Alternative: only what is needed.
  Cost later: impossible once sealed; reserved bytes are free now.
- **P-256 in Rust, 33 KB.** Alternative: `p256-m` in C, 3 KB, needs an ARM C
  compiler for the build. Cost later: impossible once sealed. The flash is there.
- **`core_img` partition on the controller.** Alternative: put the core image
  inside the controller image. Cost later: a USB flash of every controller, so
  impossible once sealed.

### Known unknowns and how the plan absorbs them

- **Time of the Rust check.** Default: accept up to 8 s. Above that, use
  `opt-level = 3` for the crypto crates, 48 KB instead of 33. BOOT has room for
  that. Measured **before** the first board is sealed.
- **The G0B1 firmware has never run on a chip.** `link-fdcan` is proven on the
  `g0b1` boards before the bootloader goes on them.
- **ECC errors after a power cut.** Default: the NMI handler. Signal: the power
  cut test on the bench.

### The mechanical work

- `plane-fd`: chip feature `stm32g0b1ce` with dual bank, a linker script per
  slot, CONFIG moved, page-wise erase, the store.
- Host tests: every state with a power cut after every flash write; every header
  field wrong once; both keys; a core file against the simulated plane.
- Bench tests: A to B and B to A; a bad signature; an image that hangs, one that
  crashes, one that never gets confirmed; 48 V cut at random moments, at least
  100 times; the held button through a crash; nodes stay on throughout.
- Docs: `site/src/operation/firmware-updates.md`, `building.md`, the pinout and
  flashing notes in `plane-fd/README.md`.

### Review asks

1. Two slots without a swap, which means two builds per release: yes / no?
2. The core checks the signature itself, not only the controller: yes / no?
3. Fall back to the other slot after five quick watchdog resets: yes / no?
4. A new partition table for the controllers, by USB, before any is sealed:
   yes / no?

---

## Open Questions

**Architecture-changers**
- [ ] 1. Is any controller already sealed, or out of reach of a USB cable?
      Decision 8 depends on it.

**Behavior definers**
- [ ] 2. Who holds the working key, who the spare one, and where are the copies?
      (Also open in ADR 0010.) Needed before the first board is sealed, not for
      the bench: that uses a test key, which must never be in a pod.
