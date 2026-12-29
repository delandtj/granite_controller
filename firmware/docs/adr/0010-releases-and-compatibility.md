# ADR 0010: Firmware releases and compatibility

**Status**: Accepted (not implemented yet)
**Date**: 2026-12-28
**Updated**: 2026-12-29 (accepted by the user: number format, tested set, and
a core outside the link range keeps its slots but takes no commands; signing
was decided on 2026-12-28)

Related: 0001 (OTA, component 11), 0002 (plane core, decision 9: update over
the link), 0003 (plane link protocol, INFO block), hardware ADR
`docs/adr/0006-plane-link-can-fd.md` (link kind in the image).

---

## Context

Every crate says 0.1.0 and has done so through every build on the bench, so
only the commit tells two builds apart. Semver would not fix that. It tells a
library's users whether an update breaks their code, and nobody links against
this firmware. Somebody running a pod asks four other questions:

1. Which of these two is newer?
2. Does this image run on this board?
3. Do controller, core and clients understand each other?
4. May this board go back to that image?

What exists today, read from the code at a33242a:

| Question | What there is | What is missing |
|---|---|---|
| Newer | commit and build time in the controller image (`image.rs`), shown on the page and in `/id` | a release number that moves; the core reports only its version, no commit |
| Board | link kind (CAN FD or I2C) in the image, checked on upload (`link_kind.rs`) | it compares with the running image, not with the board; no board revision anywhere |
| Interfaces | MQTT `v` 1 (commands with another `v` are refused), Modbus map 2 in register 14, plane link format 1 in INFO 0x01, config schema 1 (a newer one is refused on import) | the controller stores the plane's format version and never checks it; the config in NVS is loaded without looking at its schema |
| Going back | rollback to the other slot when an image fails probation | nothing stops an old image with a known hole |

Three facts shape the decision:

- **Cores cannot be updated in the field.** All cores built so far carry the
  STM32G070, are flashed over SWD on the bench, and stay on SWD for good
  (`site/src/operation/firmware-updates.md`). In a sealed pod the controller
  moves on and the cores do not. Update over the link is meant for the
  STM32G0B1 core, and its bootloader does not exist yet.
- **The version has three bytes on the wire.** INFO 0x04 carries
  major, minor and patch as one byte each, so a year of 2026 does not fit.
  Modbus register 12 carries `major << 8 | minor` and drops the patch.
- **`build.rs` requires** `CONFIG_APP_PROJECT_VER` to equal the crate version,
  at most 24 characters. Cargo wants three numbers without leading zeros.

---

## Decision

**One marker per question. The release number only says which is newer; the
firmware checks the other markers itself.**

1. **Release number `YY.M.N`**: year, month, counter within the month from 0.
   The first release of December 2026 is `26.12.0`, an urgent fix on it
   `26.12.1`. It fits the three bytes, Modbus and Cargo, and sorts after
   0.1.0. It promises nothing about compatibility.
2. **Not every build is a release.** Builds in between keep the number of the
   last release and are told apart by commit, as now. A release is a tag
   `fw-26.12.0` on a clean tree, tested on the bench. What runs in a pod is a
   release.
3. **A release is a tested set, not a lock.** It names one controller image
   and one core image. A part that did not change keeps the image and the
   number it had: release `26.12.1` can be controller `26.12.1` with core
   `26.12.0`. The release file lists both. What decides whether two parts
   work together is the link format (decision 4), never equal numbers.
4. **A controller must work with older cores**, because it will meet them.
   The plane link format is raised only for a change an older side would
   misread; a new record or a new capability bit does not raise it, since
   unknown tags are skipped. The controller states the range it supports and
   acts on it (component 3).
5. **An image states the boards it runs on, and a board knows what it is.**
   The upload compares the two and refuses a mismatch before the image can
   boot.
6. **A security number, separate from the release number.** It is raised only
   when older images must not come back. A board refuses an image with a lower
   number than the highest it has confirmed.
7. **Signed images before the first pod leaves our hands** (user, 2026-12-28:
   yes). Without a signature, markers 5 and 6 stop mistakes and not attackers.

---

## Architecture Overview

### Component Breakdown

1. **Release number** (`granite-fw/Cargo.toml`, `sdkconfig.defaults`,
   `plane-fd/Cargo.toml`, the workspace version)
   - Each part that changed is set to the release number in one commit, the
     one that gets the tag. A check fails the release when the number an image
     reports is not the one in the release file.
   - The core counts as changed when `plane-fd`, `plane-logic`,
     `granite-proto` or a dependency of theirs changed in a way that reaches
     its image. An unchanged core is not rebuilt: the file and its SHA-256
     come from the earlier release.
   - The core gains its commit in INFO, as a new tag: 4 bytes, the first 8 hex
     digits. Older controllers skip it.
   - Modbus gains one register for the third number. Register 12 keeps its
     meaning. A register that is added does not raise the map version.

2. **Image marker** (new, beside `granite-core/src/link_kind.rs`)
   - Same technique as the link kind tag: fixed magic, structure version,
     CRC-32, found in the upload stream. Fields: boards the image supports (a
     bitmap) and the security number.
   - The existing link kind tag stays as it is, because firmware already on
     boards looks for it and refuses an image without it.
   - An image without the new marker counts as "boards not stated, security
     number 0": accepted on the link kind alone, as today, until the board's
     floor is above 0.

3. **Link format check** (`granite-core/src/plane/model.rs`)
   - The controller has a lowest and a highest format it supports. Inside the
     range: normal.
   - Outside: the plane is shown with its reason, its telemetry is read as far
     as it decodes, and commands and config writes to it are refused with a
     code of their own (ADR 0009). **Slots keep their state.** A version
     mismatch never switches a node off.

4. **Board identity** (`factory` namespace in NVS)
   - A board name such as `controller-fd-1`, written once over the USB console
     when the board is commissioned, shown in `/id`. The controller has no
     strap or ID chip to read it from.
   - Not set: the board is `unknown` and only the link kind is checked. A
     warning is shown.
   - Differences the firmware can detect are not board revisions: the INA238
     and INA228 units are told apart by DEVICE_ID and stay one image.
   - The core gets the same through `PlaneType` in INFO 0x02, which exists.
     It matters once cores take updates over the link.

5. **Security floor** (`factory` namespace in NVS)
   - Raised to the image's number **when the image is confirmed**, never while
     it is on probation. A new image that fails its probation can therefore
     always fall back.
   - Checked on upload, on pull and on the manual rollback. The refusal says
     which number the board wants.
   - USB flashing ignores it: physical access is full access (ADR 0001).

6. **Release file** (`firmware/releases/26.12.0.toml`, committed)
   - Commit, both images with SHA-256, boards, security number, interface
     numbers (MQTT, Modbus, link range, config schema), the oldest core
     release tested, and a short list of what changed.
   - The binaries are not in git. Where they are kept: open question 3.

### Urgent fix

```
master   ---o----o----o----o----o---   work goes on
             \ fw-26.12.0       \
              \                  cherry-picked, or fixed there first
               o fw-26.12.1
```

Branch from the tag that runs in the field, add only the fix, test, tag. The
fix goes to master too. Raise the security number only if the old image is
dangerous to run, because that also takes away the way back.

The https restart fixed in 0da27df is a fair example: anyone on the network
could restart the controller without a password, but the nodes kept their
state. It earns a release, not a higher security number.

---

## Alternatives Considered

### Semver, starting at 0.2.0
- **The idea**: judge every release as major, minor or patch.
- **Optimizes for**: a familiar form.
- **Sharpest tradeoff**: one number for four interfaces. A change of the
  Modbus map would be "major" for somebody who only uses MQTT.
- **Bets on**: there being one public interface.

### Commit only, no release number
- **The idea**: every build is what it is; show the hash.
- **Optimizes for**: no work at all.
- **Sharpest tradeoff**: nobody can see which of two hashes is newer, and no
  build is marked as the one that was tested.
- **Bets on**: the developer being the only operator.

### Controller and core locked to the same number
- **The idea**: a controller works only with the core of its own release.
- **Optimizes for**: one combination to test.
- **Sharpest tradeoff**: every controller fix makes the cores in a sealed pod
  "wrong", and they cannot be updated there.
- **Bets on**: both always being updated together.

### Separate releases for controller and core
- **The idea**: each has its own number and a table says which pairs work.
- **Optimizes for**: not releasing a core that did not change.
- **Sharpest tradeoff**: the table grows with every release and is tested only
  in places.
- **Bets on**: cores being updated often and independently. They cannot be.

### Anti-rollback of ESP-IDF, in eFuses
- **The idea**: the chip itself refuses an older `secure_version`.
- **Optimizes for**: an attacker who has the board in hand.
- **Sharpest tradeoff**: it cannot be undone, and one mistake makes a sealed
  board refuse every image we have.
- **Bets on**: physical attacks being the threat. ADR 0001 treats physical
  access as full access.

---

## Consequences

### Positive
- "Which version is this pod on?" is answered by the release file: one release
  names both images, and the date is in the number.
- A wrong image is refused at upload instead of after a failed boot.
- An old core in a sealed pod is a supported case and not a surprise.

### Negative
- Commissioning gets one more step, the board name.
- Every release has to be tested against the oldest core in the field, so a
  core of each fielded release has to stay on the bench.

### Risks
- A wrong board name blocks good images. It can be corrected over USB, not in
  a sealed pod. So: write it before sealing, check it on the page.
- Losing the signing key ends updates for boards built with it. Two copies in
  two places before the first signed image goes out.

---

## What an Expert Would Ask

**Q: A sealed core has a serious bug. What does this ADR do for it?**
A: Nothing directly. A G070 core has to come out of the tank. The controller
can work around some bugs, and that is a reason to keep it able to talk to
old cores. Only the G0B1 core with its bootloader changes this.

**Q: The security floor is in NVS. Can it not simply be erased?**
A: Over USB, yes. Over the network only through firmware that offers it, and
none should. A factory reset keeps it: the `factory` namespace survives one.

**Q: Why not let the firmware find out the board by itself?**
A: It can see that the MCP2518FD answers, and probation already depends on
that. It cannot see a changed resistor or another regulator. A future board
could carry an ID resistor, as the power modules do.

**Q: Going back to an image with an older config schema: what happens?**
A: The schema number is checked on import only. From NVS every section is
loaded on its own, and one the older firmware cannot read falls back to its
defaults, with an event. For the network section of a sealed controller that
can mean losing the way in. So a release that raises the schema says so in its
release file, and the upload page should warn. Not solved further here.

---

## Implementation Plan

### Decisions and what changing them later costs

- **Number format.** Picked: `26.12.0`. Alternative: `2026.12.0`. Cost later:
  the long form needs a new INFO tag and a new Modbus register, and cores in
  the field would keep sending the short one.
- **A set in which an unchanged part keeps its number.** Alternative: give
  both the new number every time. Cost later: low, the release file already
  lists both images.
- **An image without a marker is accepted** until a floor is set.
  Alternative: refuse it at once. Cost later: none, but refusing now blocks
  going back to any image built before this ADR.

### Known unknowns and how the plan absorbs them

- Which board differences will matter: start with one board name per layout.
  Signal to refine: the first image that has to differ within one layout.
- How long old cores must be supported: every fielded release, for now.
  Signal: the first format change that would cost more than lifting the cores.

### The mechanical work

- Release number in the manifests, a check against the release file, the tag,
  the release file itself.
- Marker with host tests, the upload and rollback checks, the console command
  for the board name, both shown in `/id` and on the Firmware page.
- Link format range with host tests against the simulated plane.
- Docs: `building.md`, `firmware-updates.md`, `first-setup.md`,
  `modbus_map.md`.

### Review asks, all answered yes by the user

1. `26.12.0` as the number format (2026-12-29).
2. A release as a tested set, where an unchanged core keeps its number
   (2026-12-29).
3. A core outside the supported range keeps its slots as they are but takes no
   commands (2026-12-29).
4. Signing required before the first pod leaves our hands (2026-12-28).

---

## Open Questions

**Architecture-changers**
- [ ] 1. Do cores for later pods get the STM32G0B1 and the link bootloader?
      Until then every core is frozen at the release it was flashed with.

**Behavior definers**
- [ ] 2. Who may hold the signing key, and where are its two copies?
- [ ] 3. Where do release binaries live: GitHub releases of the repo, or our
      own server that controllers can pull from?
