# Handoff - granite-plane (updated 2026-12-31)

Read this first, then README.md and docs/adr/0005-chained-plane-boards.md.

**Restarting the FD batch 2 JLC order? Read docs/fd-batch2-order.md
instead: it is self-contained (what to upload, substitutions, checks,
stock tool, what to flash before the boards are used).**

**Next big job: the integration contract for software that drives
controllers (API, web, install, MQTT, block switch) and how
my_provider_compute_metal maps onto it. Read
docs/integration-metal-provider-handoff.md: decisions so far (controller
owns the switch, RB5009 VLAN mapping), the MQTT broker question, what is
still to decide.**

**PM rev C module (second pod's 48 modules): designed 2026-12-30,
ordered at JLC (planned: 50), not built or tested. JLC's audit cancelled the
first order, taking the board for 2 designs (it is one: one outline, 67 parts
once each); the user placed it again and it went through (2026-12-31). Spec and bench test list docs/pm-19v-250w-c.md, order
files fab-archive/pm-19v-250w-c.**

**Core C13: only the `g0b1` set is ordered (JLC, 2026-12-30, planned: 5, to
test firmware on). The `g070` set, 12 for the first two pods, is NOT ordered
(user, 2026-12-31). Nothing built or tested. C12 with one
land pattern for U3 that takes the STM32G070 (LQFP) or the STM32G0B1CEU6
(UFQFPN, 512 KB), J7 with more room, USART2 pads. Two order sets and what to
check: fab-archive/core-c13/README.md.**

**Core bootloader (G0B1 cores only): design proposed 2026-12-31, waiting for
the user's review, no code yet: firmware/docs/adr/0011-core-bootloader.md.**

**Immersion frames (node / infra / end frame, plane carrier)? Read
docs/handoff-frames.md. 2026-11-27: frames now take 3 x 10 self-tapping
screws (no heat-set inserts), infra and end frames have flood openings,
production prints are with the contact.**

Older sessions (before 2026-12-08) are in docs/handoff-archive.md.

**Firmware state machines (2026-12-27).** In master (bba973c); diagrams in
docs/state-machines/README.md. Node menu and Firmware tab, and every implicit state machine of
firmware/docs/state-machine-audit.md made explicit, in the controller and in
the plane core. Host tests pass. **Flashed on the bench on 2026-12-27**:
controller granite-b52b8f (since 2026-12-28 on 0da27df, updated over the
network), core
00420047 (now at 0x30) runs the plane-fd of the same branch. on, off during a
cycle, cycle and force_off pass on all 8 nodes, modules without load; what is
still to try is in the audit file. The core's old flash is saved in
~/.local/share/granite-core-backups/. For the unit resets below it
matters because a reset no longer counts a retry against the healthy slot
beside it, and a repair that did not hold is repeated on the next cycle.

## 2026-12-27: units reset by the core's Fly-Buck - START HERE

**Problem.** The units' TCA6424A expanders (U5) reset or go silent on the
bench. A reset is not harmless: a slot that is on stays on, but a slot that
is OFF comes on until the core repairs it (up to about 1 s), and a front
panel press is let go early.

**Cause, as far as shown.** U2 on the core (LM5018 Fly-Buck, the isolated
12 V, about 745 kHz). With U2 off (R11 bridged) on 48 V: four units steady
for 42 min, 930 of 930 SWD reads good. With U2 on, no cap: units flap or
stay away, SWD reads fail. Not the units, not 3V3 level (3.31 V, no dips).

**Fix.** 10 nF (100 V film capacitor with wire leads, marked 10nK100, cut
short) from GND to LINK_GND on the core: lower end of C31 to lower end of C29. Noise on 3V3 at the last
socket, 20 MHz filter, 10x probe:

| | Peak to peak | Units |
|---|---|---|
| U2 on, no cap | 792 mV | flapping |
| U2 on, 10 nF | 296 mV (about 1.5 V unfiltered) | mostly steady, see below |
| U2 off | 136 mV | steady |

### Resets with the cap fitted (plane log, all on 2026-12-27)

| Time | Units | What was going on |
|---|---|---|
| 15:49:05 | 0 | user touched a coil |
| 16:06:16, 16:08:10 | 0 and 3, same moment | user at the bench with the scope |
| 16:15:32 | 0 1 2 3, same moment | **not known** |
| 17:07:06 | 0 1 2 3, same moment, after 25 min with all 8 modules on | **not known** |

All of these are without the cap plug (below). **Quiet alone is not the pass
mark** (user: resets on touching are "a harbinger of future worries"): it has
to survive touching.

### The cap plug: no reset since it is in

A plug in the open chain socket of the last unit: 10 nF pin 1 to pin 7
(EXP_RSTN) and 10 nF pin 13 to pin 7 (3V3), all in the row with the square
pad, the same film capacitors. Core with its 10 nF, U2 on, 48 V:

| Run | Setup | Result |
|---|---|---|
| 17:40:44 to 18:14 | unit 2 had its own cap across R30, XT60s out | 0 resets |
| 18:15:17 to 18:50 | **no unit with its own cap**, XT60s out, about 1 min of touching at 18:49 | 0 resets |
| 18:52:16 to 19:08 | same, XT60s in, modules off, controller USB out, touched at 19:04 | 0 resets |
| 19:08 to 20:17, still running | **same, all 8 modules on** (switched on one by one, no load), touched by the user in that hour | **0 resets** |

**So cap on the core + plug passes the touch test, on one core.** The user
confirmed that the ST-LINK was off the core for the last run. The exact spots
touched in it are not noted.

**The touching at 18:49 does not count as a pass**: the ST-LINK on the core
and the controller's USB were both in the PC, which ties GND to LINK_GND
through the PC. Repeat it with neither. The same setup without the plug has
not been run either, so the plug is the likely, not the proven, difference.

### Bench state at 19:03

- Core UID 00270027-31355106-32363533, address 0x30, image 428a0c4, 10 nF
  fitted, R11 blob removed. Controller granite-b52b8f at 192.168.64.163 (web
  password: docs/handoff-archive.md), powered by the core.
- Four units without own caps, plug and both JP301 jumpers on the last one,
  **XT60s in (48.2 V on all four)**, 8 modules present, all off. A cold start
  can bring every slot up ON.

### Two units with a bad U5

Expander silent in every position tried on the quiet 3.3 V (48 V off, U2
off), while the three current monitors answer. The second one, from the
shelf, was tried in positions 3, 2 and 1; the boards it swapped with answered
in the same places. Two of roughly ten tried, if the user confirms they are
two different boards. Keep both unrepaired until they were looked at under
the microscope (U5's top edge: INT, 3V3, SDA, SCL, RESET, 3V3, ADDR, GND from
the left): it may be an assembly fault to raise with JLC.

### Next, in this order

1. Done 2026-12-27, see the table: touch test with the modules off and on.
2. Same with the plug out, once, to know what the plug does.
3. If 1 fails: 10 ohm (4.7-22) in series with C13 on the core's back.
4. Done 2026-12-27 about 21:44: first core (UID 00420047-..., now 0x30) with
   its 10 nF and the plug, new plane-fd, 48 V, ST-LINK wires and controller USB
   off, nodes 2 4 6 8 on and 1 3 5 7 off, no load. The user touched everything
   within about a minute: 0 resets, no unit lost, no slot changed. So two
   cores pass. Short run; the exact spots are not noted.
   Followed by an on/off run, 21:49 to 22:53 the same evening: 104 rounds,
   3253 commands, in random patterns (staggered, random order, all 8 at once,
   every port on its own), no load, nobody touching. 0 unit resets or
   dropouts, 0 core or controller restarts, max 41 C. One bad round: an `off`
   sent while the controller was not connected, the PC with the broker having
   just woken from sleep (22:45:58 to 22:50:43). An hour, not a night.
   Script, log and raw MQTT: ~/.local/share/granite-bench/ on the workstation
   (soak.py; start with systemd-run --user and keep the PC awake).
   2026-12-28: 8 h 45 min on 48 V with all modules off: 0 resets, 0 segment
   errors. Node 8 has had a load of about 11 W since that evening.
5. All units tested four at a time on the stick's 3.3 V before they go into a
   pod: `tools/bench/testunits.py`, about 20 s per round after the 3.3 V
   comes on, numbers the boards, writes tools/bench/unit-results.csv. Pull
   the 3.3 V wire before each swap. Tried on simulated boards only so far:
   put a known bad board in the first round. It does not test the 48 V side.
6. Firmware: repair a reset expander faster than once a second. An idea,
   nothing designed.
7. Controller memory, not caused by the state machines: with MQTT over TLS on and a script
   opening a new https connection per request, free heap fell to 3844 bytes
   (ba7087d, 2026-12-27); about 100 KB free at rest. Older firmware was not
   measured the same way. In the on/off run (MQTT only) free heap stayed at
   95 to 104 KB, no leak, but the largest free block was down to 14 KB once
   (22:39:48, for 10 s at most).
   2026-12-28: the state machines are not the likely cause. The heap starts
   64 bytes later than in the image before the merge; stacks and socket
   limits are unchanged. One https client costs about 36 KB, so two plus a
   broker reconnect would explain it. Same https test on the image before the
   merge (96d199e+dirty) and after it (42ba228), heap low in KB: at rest 80
   and 78, one client 47 and 54, two clients 38 and 40. No real difference.
   Found on the way (2026-12-28): four https clients opening a connection
   per request restarted the controller (42ba228) through the task watchdog:
   TLS handshakes back to back in httpd, the idle task starved for 10 s.
   Not memory. No password needed to do it. Fixed in 0da27df: X25519 off
   (P-256 has hardware, handshake 410 -> 135 ms) and one tick of pause before
   every handshake (`--wrap` in build.rs, http.rs). After the fix: 4 clients
   for 25 s and 4 clients only connecting for 25 s, no restart. About half
   the requests of 4 clients are cut off, probably by the limit of 2 https
   connections, so scripts must retry. Heap low 36 KB with 2 clients, 27 KB
   with 4 (19 KB in a second run). The image before the merge restarts the
   same way (task watchdog in httpd, 82 s after boot), so the bug is older
   than the merge. The other slot now holds that image: a rollback brings
   the bug back, until the next update overwrites it.

If it passes, today's boards are usable per block with: 10 nF on the core
(C31 lower end to C29 lower end) and one plug. Three per block, 18 per
pod of 6 blocks, of the same 10nK100 film capacitors as in the test (core and
plug; only the one unit with its own cap had a 1206). The user is buying 30.
Not known: how they take the immersion fluid.

### How many boards, and the next unit revision

User, 2026-12-27: a container has **6 pods**; the 50 units are for one
container and fill 2 of its 6 pods. More units follow, and what goes into the
pods will change: other blocks, other mainboards. So the fixes go into the
unit design now, not as a plug. (docs/container-power.md still says 2 pods
of 48 nodes per container: ask before changing its power sums.)

For the next unit order, proposed, not drawn, on **every** unit so that all
boards are the same and any board can be last:

- 10 nF from U5's RESET pin to GND, at the pin, and about 1 kOhm in series
  between the bused EXP_RSTN and that pin. R30 (10k pull-up) then belongs on
  the bus side.
- 10 nF + 1 uF on 3V3 to GND at the chain connector.
- ADR 0005 decision 4 already asks for the cap at R30; the series resistor
  and the 3V3 caps are new. The core's 5 ms reset pulse is long enough.

### Core rev C12 (never ordered; followed by C13)

power/pp-48-core-fd in master is C13 since 2026-12-30; C12's KiCad source is
at commit 4752353, its fab set stays in fab-archive/core-c12. The cores in hand are batch 2:
fab files in fab-archive/fd-batch2, KiCad source at commit 428a0c4. **12 cores in one JLC order** (user,
2026-12-27; for bigger orders another fab is possible, then the BOM needs
manufacturer part numbers, it only has LCSC numbers). Order sheet with the
checks before paying: fab-archive/core-c12/README.md.

- C36 10 nF 1 kV across the gap beside L2; R27 10R in series with C13.
- R304 1k from EXP_RSTN to 3V3 at the chain connector (added 19:02): the bus
  only had the units' 10k each. The MCU pin sinks 3.3 mA for it.
- Empty: C37 (second cap), R28 / C38 (snubber on SW2), JP2 + J4 (U2 off,
  external 12 V, 12.5 V max), J7 (SWD on 2.54 mm: RST CLK DIO GND 3V3).
- Layout: SW2 had a 25 mm ring on B around U2 to reach R13, gone now; C12
  at U2's supply pins. How much this helps is not measured.
- ERC 0, DRC the known 6, parity 0, isolation 0, 64 BOM lines in stock for
  12 on 2026-12-27. The user approved the layout on 2026-12-27.
  The fab set is in fab-archive/core-c12/.
- Copper: power/pp-48-fd/tools/core_c12.py on the batch 2 board after
  fdsync.py. gensch.py core also rewrites firmware/plane-core-fd-pins.toml
  (its ADR0 comment is right since C13).
- **J7 (SWD on 2.54 mm) fits, but barely** (user, 2026-12-27, looking at the
  layout). Leave it as it is for this order. Give it more room in the next
  core revision (and tidy the 3V3 hump at C18 / C20 on the back), and try a header in it before fitting one for good.
- The worktree ../granite-core-rev-c12 (branch core-rev-c12) can go once the
  user has closed it in KiCad.

### Switch supply: cheaper than the DQD50 (user, 2026-12-27, nothing ordered)

The user finds the CUI DQD50 (about 40 euro) too dear for every block: a full
container is 6 pods x 6 blocks = 36, about 1440 euro.

- The switch (budget 30 W, 2.5 A at 12 V) cannot run from the controller or
  the core: U2 gives about 0.1 A, D10, the traces and the link about 1 A.
  J4 on core C12 is for about 0.5 A in, 12.5 V max, no fuse.
- Isolated 48 to 12 V modules at JLC, price at 40 and stock on 2026-12-27:

| Module | LCSC | Power | Price | Stock |
|---|---|---|---|---|
| TDPOWER TURB4812LD-40WR3 | C5441805 | 40 W | about $12 | 50 |
| YLPTEC VRB4812LD-50WR3 | C41355399 | 50 W | about $14.50 | 22 |
| TDPOWER TVRB4812YMD-30WR3 | C5441763 | 30 W | about $9 | 62 |

  Datasheets not read yet. The TDPOWER ones are listed up to 72 V in. They
  need the small board of ADR 0008; guess $17-20 per block all in.
- Keep it isolated: without, the switch's case and shields become bus GND.
- Proposed, not decided: the DQD50s already ordered for the first blocks;
  for the later pods our own 12 V, drawn with the new block layout (two
  switches = two modules), perhaps with on/off and a current reading.
  controller-fd has no free output for on/off (ADR 0008).
- First: **measure a real switch** with all ports busy (30 W is an estimate),
  and leave one or two modules in the immersion fluid for a while.

### Tools (tools/bench/)

- `watch.py SECONDS LOGFILE`, `nodes.py`: unit states, plane log, modules
  through the controller, read-only; password on stdin. Does not disturb the
  bench. A power cut ends the watch's login.
- `planelog.py`, `chan.py ELF DIR`, `slots.py ELF DIR` (DIR = tools/bench):
  the core's RAM over the ST-LINK stick. Only with U2 off; the addresses are
  those of image 428a0c4.
- `v3.py`, `plot.py` with tools/sds_capture.py: the Siglent at .164.

### Lessons

- **Flash a core with 48 V OFF, on 3.3 V from the USB stick** (probe
  0483:3748:37C3BF71064E57343642291843), ribbon on J6. On 48 V, U2 corrupts
  SWD. Never both supplies. The EEmaker probe looks dead (SCK). This cost
  three days. site/src/commissioning/flash-core.md still says otherwise:
  **to correct**.
- The scope's ground clip earths the chain: probe on or off only with 48 V
  off, and expect resets while it is handled.
- Controller D4:05:92:B4:42:68 is still empty.

### Also open

- **Web login: ENTER does nothing, the button works** (user, Vivaldi). The
  page is a plain form with a submit button, no fault found in it. Guess: the
  password list takes the key. Wanted: does it work in a private window? Do
  not test with a headless Vivaldi, the keys go to its address bar.
- KRT updated to v0.25.1 (was 4e4a8fb37), router built from source,
  pcbkit krt-reroute tested on the C12 board.

## Open items carried over (details in docs/handoff-archive.md)

Not re-checked on 2026-12-10; some may be stale. The section in the
archive where each one is described is in parentheses.

Bench and firmware
- TCA6424A expanders reset mid-run: cause found 2026-12-14, the bused
  EXP_RSTN line has no filtering (touching a module coil resets every
  expander at once). Fix proposed: 10 nF on each /RESET plus a longer
  core pulse; bench-bodge one unit to confirm. The watcher (a57f5fc)
  still catches and undoes it. (2026-12-14 below; 2026-12-02,
  2026-11-30)
- 48 V arriving at a unit after the core is up trips every slot that
  was left on; the plane does not blank the latches while a unit's
  input comes up. (2026-12-14 below)
- On the next 48 V cycle: check nodes stay intended-off, no duplicate
  slot_on / slot_off or extra power_off jobs. (2026-11-29)
- `NO_LED_AFTER_CYCLE` is sticky on empty slots: confirm on the bench,
  then decide when it should clear (reporting contract). (2026-11-25)
- Empty-slot ID threshold (ba13f36): slot A of an empty unit must read
  class 0, untried. (2026-11-25)
- Unit 1 latched off with no load; module VIN ~1.2 V with the slot off
  on every slot: meter / scope checks listed. (2026-11-25 late)
- Not done: a `cause` field on the trip event (needs a wire field).
  (2026-11-30 / 12-01)
- Setup page assets at 97.6 of 100 KB; no API route sets the switch
  login password. (2026-11-30 / 12-01)
- ADR 0008 (firmware/docs/adr, proposed): jobs and commands as state
  machines. (2026-12-02)
- A node with an on-board SMD power LED (no PLED header) cannot use PWR
  safely; keep its boot policy `leave`. (2026-11-29 late)
- INA228 path untested on hardware until batch 2 units arrive.
  (2026-11-12)

Hardware next revs and orders
- G0B1 for the later pods. JLC, 2026-12-30: CCT6 22 pieces ($13.70), CET6
  263 ($22), CEU6 1245 ($5.00, the one core C13 is drawn for). To prove the
  firmware: a CET6 on a core in hand (U5 and Y2 off). ADR 0002
  flash layout for 256 KB, plane-boot then link updates. G070 cores
  stay on SWD (image ~54 KB, over the 52 KB slot). (2026-11-25)
- core-fd next rev: done in C13 (BOOT0 = SWCLK and NRST are on J7).
  (2026-11-25: core-fd next rev)
- unit-fd next rev: 10 nF on each TCA6424A /RESET (U5 pin 28), with
  the core's EXP_RSTN pulse raised to 5 ms. (2026-12-14)
- unit-fd next rev: replace the front-panel JST GH (J2 / J52). Too fiddly to
  crimp, pre-crimped leads hard to find (user, 2026-12-31). First candidate
  JST PH 4p, 2.0 mm; check that it fits the 8.25 mm the GH takes and clears
  the frame clips. The 50 units in hand keep GH: docs/block-bom.md.
- PM boards next rev: COILANK land for the coil. (2026-11-23)
- Batch 1 boards: decide the slot-FET rework. Pod: protection outside
  the fluid, frames checked before filling. (2026-11-12)
- Controller power from the first core: its isolated 12 V is designed
  for ~100 mA, the controller needs ~0.2 A. (2026-11-29)

Infra
- RB5009 metal provider: the admin login works since 2026-12-15
  (below); resume the provider work from
  docs/integration-metal-provider-handoff.md.
- Workstation lacks clang21 (clean granite-fw build fails). (2026-12-08
  remote, below)

## 2026-12-23: unit resets - the reset pin needs 4 ns, cap across R30, new log lines

- **Datasheet check:** the TCA6424A's shortest /RESET pulse is **4 ns**
  (SCPS193D), not ~500 ns. The bodge at J301 (2026-12-21 below) is
  **replaced**: J301 is 40 mm from U5 pin 28, and that trace picks up
  spikes of its own.
- **Bodge:** 10 nF 0402 piggyback **across R30** (back side, behind U5,
  2.5 mm from pin 28), on every unit. It ties the line to 3V3, which C9
  (100 nF) ties to GND next to it. The core's 5 ms pulse still works.
- **The log could not tell** a reset from a bad read, nor one reset a
  second from thousands: the check runs once a second. New plane log
  lines (reflash the core to get them):
  - `unit reset seen 0`: a clean reset, the registers at FFFFFF.
  - `unit cfg 0 xxxxxx then yyyyyy`: anything else. xxxxxx is what was
    read, yyyyyy the same registers read again at once. A right second
    value = a bad read, not a reset.
  - `unit reset again at once 0`: back at its defaults within
    milliseconds of being configured, so it resets many times a second.
  - `unit 0 0x22 silent, ina 3/3`: the expander does not answer, but
    the unit's three power monitors do: segment, joint and 3V3 are
    fine, so it is the expander or EXP_RSTN. `0/3` = the segment, the
    joint or the 3V3. Logged when the answer changes.
- **Not proven:** that units 0 and 3 went silent (2026-12-15) because
  they were being reset over and over. `3/3` would support it.
- **Bench order:** flash the core (mind SW1, straps read inverted since
  8c5a25b); 48 V minus to PE at one point; JP301 caps on the last unit;
  3 or 4 units without the R30 caps, note the lines; caps on R30, same
  run, then touch the coils. Still resets: scope 3V3 and pin 28 at U5.

## 2026-12-21: context session, no bench work - next: I2C stabilization

The user is back from Copenhagen; their parts are being shipped from
there, hoped for 2026-12-22. Bench work waits for them. This
session pulled 29 commits, rebuilt the context and wrote down what the
user learnt building a full block in a test aquarium.

Next session, in order:
1. **I2C / EXP_RSTN stabilization** (2026-12-14 below for the cause):
   - bench earthed: 48 V minus to PE at one point,
   - JP301 caps back on the last unit (pulled on 2026-12-15),
   - (superseded 2026-12-23: solder it across R30, not at J301)
     tack 10 nF on EXP_RSTN to GND on every fitted unit; firmware
     already has the 5 ms EXP_RSTN pulse (a742309). Solder it at J301
     (the 14-pin chain plug), not at U5: U5 (TCA6424A, 5 x 5 QFN near
     the board centre, reference hidden on the silk) has 0.5 mm pads,
     pin 28 on the side facing the XT60, GND pin 25 three pads right.
     J301 is through hole: front side up, XT60 at the top right, J301
     is the 14-pin on the left edge. Its inner column (away from the
     edge), counted from the top: row 1 = pin 1 EXP_RSTN, row 4 =
     pin 7 GND, 7.62 mm apart. A leaded 10 nF ceramic (or 0805 / 1206
     on two short wires) between those two joints. Same net as U5 pin
     28 about 4 cm away (R30 10k pull-up on the back behind U5); only
     that trace stays unfiltered, fine for the test. The next unit rev
     puts the cap at pin 28,
   - touch the coils and watch the plane log for `unit reset seen`;
     if resets remain, scope 3V3 and EXP_RSTN at the expander,
   - the real block has a ~10 cm 2x7 ribbon between core and unit 1:
     test with one fitted once the cables are made.
2. Units 0 and 3 lost behind the RB5009 (2026-12-15 below): the user
   planned a fresh 4-unit lab setup instead; the J301 swap test stays
   valid if they come back.
3. Frames, with the aquarium block at hand: see docs/handoff-frames.md,
   section "First block in the aquarium" (2026-12-21) - orientation,
   core place, the cooler hole through the infra frame, how the carrier
   sits on the frames (does not add up yet), cord and XT60 lead
   rework.

Decided / learnt today:
- Block orientation: plane carrier with the unit XT60s at the bottom and
  the node outputs at the top (Strix barrel jacks are near the top). The
  infra frame always sits at unit 1's chain plug end (the chain is
  directional). The core does not fit on the carrier (block too short by
  ~33 mm): it goes on a ribbon; where it lives is open.
- Flat cables per block (specs for the RS order in handoff-frames.md):
  2x7 core -> unit 1 male-female ~10 cm, 2x3 controller -> core
  female-female ~50 cm. No core -> unit link cable: one plane per block,
  so CAN is controller - core only; terminate on the controller and the
  core's JP1. In the aquarium block the core is plugged straight into
  unit 1, so the link joint mates and the bus runs to the last unit:
  keep JP301's caps on there.
- Shared I2C with DIP-switch addresses instead of the rotating 4
  channels: rejected. The TCA6424A has 2 addresses only, and per-unit
  segments keep a stuck unit from taking down the plane.

Not checked today: whether the workstation still lacks clang21.

## 2026-12-15: the bench now lives behind the RB5009

- RB5009UG+S+ (RouterOS 7.23.4 long-term, identity RB5009UG), WAN
  ether1 by DHCP on the old lab net (10.1.1.93). Admin login: ask the
  user (not in git). REST API on http://10.40.0.1/rest works.
- LAN bridge 10.40.0.0/24 (gw 10.40.0.1, DHCP .100-.199, PXE options):
  laptop on ether7 (10.40.0.199), SFP+ in use. Provider lease
  10.40.0.11 "N1" reserved.
- granite-mgmt bridge on ether8, 10.10.0.0/24 (DHCP .100-.250), VLAN
  100 `granite-data` on it bridged into the LAN, as in
  docs/integration-metal-provider-handoff.md. **granite-b4499b is at
  10.10.0.250** (HTTPS answers, API needs auth).
- Firewall: LAN -> granite-mgmt dropped, except source address list
  `granite-operators` (added by someone else on 2026-12-15, now lets
  the laptop in).
- Container `hero_box` (my_provider_compute_metal, mycelium,
  hero_router) on a USB disk labelled `hero`; wg-operator 10.77.0.6/24.
- Weak admin password and telnet / ftp / plain www are fine by the
  user (2026-12-15): the router sits behind a NAT firewall.

### Same day: plane 0 behind the RB5009 - units 0 and 3 gone
- Controller granite-b4499b, admin login works (ask the user for the
  password). Core plane 0 at 0x30, units 1 and 2 present, **units 0
  and 3 lost**: `unit reset seen 0` / `3` every second, then `unit
  lost` for both at ~922 s (~15 min after boot, not at power-on).
  First and last unit again, as on 12-14 (4 units: 0 and 3; 3 units:
  0 and 2; 2 units: 0 and 1).
- They NAK at 0x22 on every 2 s re-scan and after two `plane_reboot`s
  (core boot 2 and 3, fresh EXP_RSTN): no expander answers on those
  channels, so not a glitch that clears. `unit_reset` is refused for
  a unit that is not present.
- Termination: caps were on the core (JP1) and the last unit (JP301),
  three ends with the controller. Core caps removed; then the last
  unit's too as a test: no change to units 0 / 3. **Put the caps back
  on JP301 of the last board.**
- Two GMKtecs (test) on nodes 1 and 2 = unit 0: with unit 0 lost its
  slots sit at the hardware default ON and cannot be switched.
- Nodes 5 and 6 were on after the power cycle (expander default,
  `intended_state_lost`); `power_off`ed, all of 3-6 off and held over
  the reboots. Node 5 read 0 V while on with a warm module: the
  voltage reading is suspect, meter slot 4 when it is next on.
- Not yet: the controller shows `dns: []` and no SNTP sync although the
  router's DHCP hands out DNS 10.10.0.1.
- Next (user, decided later the same day): a full new lab setup with
  4 units instead of debugging this one. The swap / J301 checks below
  stay valid if the dead units come back.
- Probe points without touching U5: J301 (2x7 chain plug, THT, solder
  side on top, left edge), inner column odd pins: row 1 EXP_RSTN, row
  6 the unit's own SDA (outer: SCL), row 7 +3V3 (outer: GND). Swap
  test: if the dead positions stay, it is the chain ends; if they
  follow the boards, 3V3 / EXP_RSTN / own SDA-SCL on those boards.
- ADR 0005 decision 8 (proposed): status LEDs on the unit, b1e8f90.

## 2026-12-14: plane 0 on the demo bench - EXP_RSTN, late 48 V, idle heat

Setup: granite-b4499b (10.1.1.88, image 9303b11 with commit and build
time embedded, see 2026-12-13), pp48_chained core at 0x30 (plane 0),
units chained in front of it. A GMKtec mini PC on node 4 (plane 0 slot
3, unit 1), power cable only, no front-panel cable: node 4 is set to
`front_panel: false`, its BIOS does not auto-boot on AC restore (a PWR
press started it once), it is off (`off` = rail cut, no shutdown on
such a node). Nodes 1-3 have modules and no hosts. All nodes off at
the end of the session.

Units 0 and 1 are fitted at the end of the session. Unit 2 is out
(either board resets constantly in that position) and so is the
suspect fourth unit.

Note on units: plane telemetry is volts in 10 mV, amps in mA, watts in
0.1 W. An idle module with its rail on reads ~1.7 W, not 17.

### TCA6424A resets: the bused EXP_RSTN line
- What was seen:
  - 4 units: units 0 and 3 lost / reset.
  - 3 units: unit 2 reset 1-3 times a second (two different boards in
    that position), unit 0 about once a second.
  - 2 units: an occasional pair of resets, units 0 and 1 in the same
    tick.
  - Each reset puts the unit's slots back ON (hardware default):
    `powered while off` on empty slots, and once `slot tripped`.
- Termination (JP301 caps on the last unit) changed the pattern, it
  did not cause it. With caps on unit 2, unit 0 also reset; with them
  off, unit 0 went quiet but unit 2 kept resetting. The last unit still
  needs its caps for CAN.
- The clincher: touching a module's coil (on the 0-48 V switch node)
  reset both expanders in the same tick, and the second time tripped
  node 2's slot. Repeatable by hand.
- Caveat: the bench is not earthed (48 V supply and laptop floating).
  The supplies' Y-caps leave the whole DC side at a share of mains, so
  a finger also injects 50 Hz leakage. The touch result may be partly a
  bench artifact. Redo it with 48 V minus tied to PE at one point. The
  untouched resets of the 3-unit chain were seen floating too.
- The circuit:
  - Core PD0 is open drain (plane-fd core_pins.rs, 1 ms pulse
    `EXP_RESET_MS`).
  - The line runs through every 2x7 joint (pin 1) to each unit's R30
    (10k to 3V3) and U5 pin 28 (TCA6424A /RESET).
  - There is no capacitor anywhere on the line. The TCA6424A needs a
    low pulse of only 4 ns (SCPS193D; the ~500 ns here before was its
    time to reset), so any coupled glitch resets every unit at
    once. A longer chain picks up more.
- Fix, unit board, next rev:
  - 10 nF from U5 pin 28 to GND, at the part. With 10k that is a
    ~100 us filter, and it stays the same whatever the chain length (n
    R and n C in parallel).
  - 100 nF would need a ~5 ms reset pulse, because 1 ms only reaches
    63 %.
- Fix, firmware: `EXP_RESET_MS` raised to 5 ms (2026-12-14, ADR 0002
  decision 7g).
- Optional: a ~2.2k pull-up at the core end, so a single-unit chain is
  held firmly too.
- To confirm on the bench: tack 10 nF on pin 28 of each fitted unit,
  touch the coils, watch the plane log. If resets remain, scope 3V3 at
  the expander (local decoupling next).

### Plane address straps inverted (2026-12-14, user)
- plane-fd now reads a closed SW1 switch as 1: all OFF (as delivered)
  = 0x30, so a single-plane setup needs no switch set.
- **Every core flashed before this moves address when reflashed**
  unless its SW1 is flipped (address 0x30 + N becomes 0x37 - N). That
  changes its node ids (node = 8 x plane + slot + 1) and orphans their
  per-node config. The demo bench core (SW1 all ON, 0x30) becomes 0x37
  on reflash: set its SW1 all OFF at the same time. Same for the cph01
  cores recorded 2026-12-09.

### Other findings
- **48 V plugged into the units with the core already up** (the units'
  LM5069 handles a live XT60 plug):
  - Slots 0, 1 and 2 tripped. Slot 1 tripped twice: again after the
    power-up latch clear, probably plug bounce.
  - `clear_latch` and then `on` recovered all three.
  - Firmware gap: hold or blank the slot latches while a unit's input
    comes up, then clear them.
- **Cutting node 1's rail (`power_off`) once made the core drop off
  CAN** (job `link_lost`):
  - The LED_RUN blinked very fast, which is not one of the defined
    patterns, so probably a reset loop. Not confirmed; no ST-LINK was
    attached.
  - A power cycle brought it back.
  - The same `power_off` later, one node at a time, was clean.
  - Likely the same family as EXP_RSTN, a switching transient. If it
    repeats, attach SWD and read RCC_CSR.
- **`off` on nodes with `front_panel: true` and no front-panel cable**
  waits ~30 s, logs `no led after cycle` and leaves a sticky
  `cross_check`. Expected per nodes.md. Setting `front_panel: false` on
  nodes 1-3 would make them `power_on` / `power_off` nodes.
- **Intended-off survives a controller reboot** (the plane keeps it). A
  full 48 V / core power cycle resets the expanders, so an off slot can
  come up ON until the core re-applies it (`powered while off`).
- **A unit that is LOST still reports its last V / I / P** (48.07 V,
  38 mA) in /api/v1/planes/0. It should zero them or mark them stale.
- **Idle module heat**: about 1.7 W per node with its rail on and no
  host; the coils reach 45-50 C on the open bench.
  - The LM5116 has DEMB to GND through 10k, so diode emulation, but no
    pulse skipping: it switches every cycle at full frequency.
  - That is fine thermally, but 64 idle nodes come to about 110 W.
  - Switch empty slots' rails off in operation; PM rev C could use a
    converter with a light-load mode (docs/pm-rev-c-handoff.md).
- The `granite-sim` flow test `first_boot_then_power_a_node_on` failed
  once at `action_done` (flow.rs:209) and passed when rerun: flaky.

## 2026-12-13: granite-b4499b as the demo controller, from scratch

- granite-b4499b (the home-bench controller-fd) is now the demo
  controller: on the laptop's lab network, 48 V supply, USB console, no
  flat cable. One core still answers on CAN (1 of the scanned
  addresses), bus clean.
- Factory-reset from the console (`factory-reset CONFIRM`): config,
  stage and secrets erased; device id, cert, recovery token and fleet
  key kept. Then reflashed with master 3da4e10 (flash-controller.sh
  without `--entry`; token in
  ~/.config/granite/controllers/granite-b4499b.txt, the user has it as
  the demo recovery key).
- No DHCP at first: the Sodola still had VLANs that kept the
  controller off the laptop's segment (tcpdump on the laptop NIC saw
  none of its frames). The user reset the Sodola; the controller then
  got 10.1.1.88 (DHCP, gw 10.1.1.1), HTTPS answers.
- Opening the USB console resets the C6 (boot reason external) despite
  DTR/RTS low.

Next steps:
- Set the admin password (setup page or `set-password`).
- MQTT: off after the reset; to set up later (the user's call).
- Old crash record (task_watchdog in the console task, boot 76) still
  stored: `crash clear` if not needed.

## 2026-12-10: controller bench on the road - probe, late-link fix

Goal: controller pod1-block1 (granite-b52b8f) on the laptop's lab
network with a DS18B20 probe. Done.

- **DS18B20 probe pinout** (controller-fd J4-J7, JST-PH 3p, from the
  netlist): pin 1 +3V3 = red, pin 2 OW_DATA = yellow, pin 3 GND =
  black. One probe on the bus, found at boot (`probes: 1 on the bus`).
  Console `probes` / `probes scan` show them (added later that day).
- **Fixed (179dd01, pushed): a link that came up after boot needed a
  reboot.** `bring_up` in granite-fw/src/platform/net.rs returned the
  10 s link-wait timeout with `?`, which dropped the W5500 driver and
  left the monitor loop on `Link::Down` for good. Now a warning; the
  driver keeps running, DHCP starts on the connected event, the
  monitor loop picks up address, mDNS and SNTP. Verified on the board:
  booted unplugged, cable in at ~45 s, DHCP lease and HTTPS within
  seconds.
- granite-b52b8f was reflashed with that fix (flash-controller.sh
  without `--entry`); the image reports `21293f7+dirty` because it was
  built before the commit, the code equals 179dd01. It is at 10.1.1.137
  (DHCP) on the laptop's network.
- **No DHCP on the first try was the lab switch, not the controller:**
  the Sodola (192.168.64.241, admin page reachable after adding
  192.168.64.10/24 to the laptop's USB NIC) still had its home VLAN
  layout, so the controller's port was not on the VLAN that reaches
  the local router. The user dropped all VLAN config on it.

Next steps:
- Move `~/.config/granite/controllers/granite-b52b8f.txt` (recovery
  token, written by flash-controller.sh) into KeePassXC
  (`cph01/pod1-block1`), then delete the file. Same open item as
  below: it is still not in the flash log either.
- Redo the Sodola's VLAN config before it goes back to the home lab.
- Done the same day: console `probes` (last readings from the sense
  task's snapshot) and `probes scan` (rescan, wait for the fresh read).
  Two probes on granite-b52b8f: 170b25541f934428 and 910625917adf9428,
  ~24-25 C on the desk.

## 2026-12-09: cores fixed and recorded, tools/flash-core.sh

Goal: three plane cores flashed, working and traceable. Done.

- **All three cores good**, on master (plane-fd unchanged since 931134f),
  `MCP2518FD up, node 7`, SW1 address 0x37. Recorded by chip UID in
  granite_cph01 flash/README.md (102ed16). Tag = UID's first word
  (words 2 and 3 are shared within a batch):

  | Tag | UID | Note |
  |---|---|---|
  | 001d0048 | 001d0048-31355106-32363533 | |
  | 001a0047 | 001a0047-31355106-32363533 | U5 reflowed, see below |
  | 00420047 | 00420047-31355106-32363533 | |

  The user still has to write the tags on the tie-on tags (the cores
  were untagged; on 2026-12-09 they were told apart by their boot log).
- **Core 001a0047: dead CAN link, fixed by a reflow of U5.** SPI and
  the 40 MHz crystal passed (RAM echo, osc ready) but the switch to CAN
  FD normal mode timed out every retry (RXCAN never saw 11 recessive
  bits; PB8 on the same `/CAN_RX` net read high, so U4 RXD drove it).
  Suspected open U5 pad 2 (RXCAN), not measured before the reflow; an
  iron-and-flux reflow fixed it. Watch it for a recurrence.
- **tools/flash-core.sh** (afe2766, 9cc7779): builds plane-fd, reads
  the 96-bit UID (0x1FFF7590) and DEV_ID over SWD, flashes, reads the
  RTT boot log for `--secs` (default 6), checks for `MCP2518FD up`,
  appends a row with `--log` (UID, image commit, address, CAN result,
  `--note`). Non-zero exit on a CAN failure, row still written; no row
  when there is no boot log at all. `--no-flash` resets and records.
  site/src/commissioning/flash-core.md points at it. Gotchas met:
  `UID` is a bash readonly variable; `probe-rs read` prefixes the
  address (`0x1fff7590: w0 w1 w2`).
- 931134f: plane-fd logs why the MCP2518FD did not configure (spi, ram
  echo, clock, mode change timeout).

Next steps:
- Controller pod1-block1 (granite-b52b8f) is still not in the flash log
  or KeePassXC (see below): the user runs flash-controller.sh with
  `--entry cph01/pod1-block1 --log ...` in their own terminal.
- The flash log's "Pinned images" table is still empty: fill in the
  plane-fd and granite-fw commits once the images for the site are
  settled.
- Open question: does the flash log want the core's slot (pod/plane)
  once cores go into planes? Today the note column is free text.

## 2026-12-08: laptop session - cores, first CPH controller, granite_cph01, flash script

- Laptop (proartp16) passes tools/check-flash-env.sh; cores flashed
  there with the master image (INA228-capable) over the pogo SWD. One
  had a dead CAN link (fixed 2026-12-09, above).

**First Copenhagen controller and the site repo**

- Copenhagen container (granite_cph01): 2 pods, 6 blocks each, one
  controller per block = 12 controllers; 4 storage + 3 AI nodes, all in
  the pods. Controllers on vlan1 (management).
- New private repo **forge granite/granite_cph01** (local clone
  ~/Granite/Infra/granite_cph01): pod pages (block -> controller table,
  plane/slot -> node table), network/, flash/ (pinned images, flash log),
  secrets/ (.gitignore lets only `*.enc.*` in).
- **Secrets: KeePassXC** database `secrets/granite.enc.kdbx` in that repo,
  opened with master password + key file `~/.config/granite/granite.keyx`
  (mode 600, never in git; the user hands it only to the people who need
  it, separate channel from the password). Layout: `cph01/podN-blockM`,
  username = device id, password = recovery token, notes = MACs, fw,
  cert; `-admin` entries for admin passwords; `fleet/` for the fleet key
  and MQTT CA. This settles the kdbx question of the section below.
  sops/age was considered and dropped (no per-person key management).
- **tools/flash-controller.sh** (9755ac6): one run installs what is
  missing (pacman via sudo, rustup), builds granite-fw, flashes
  (bootloader + partitions + ota_0), reads id, MACs and the recovery
  token from the console (tools/controller-console.py, pyserial), adds
  the KeePassXC entry (reads it back; refuses to overwrite a different
  token) and appends a flash-log row. Token never printed unless
  `--show-token`. Tested end to end against a scratch database.
- **Controller granite-b52b8f** (eth MAC d4:05:92:b5:2b:8f, base
  :8c) is **cph01 pod1-block1**. Arrived blank (boot loop `invalid
  header: 0xffffffff`, normal), flashed with master. Its token is **not
  recorded yet**: the database exists (empty, committed) but the user
  still has to run, in their own terminal (it asks for the database
  password):
  `tools/flash-controller.sh --entry cph01/pod1-block1 --log ~/Granite/Infra/granite_cph01/flash/README.md`
  then fill in pods/pod1 block 1 and commit the database, log and pod
  page in granite_cph01. The token is still readable on the controller
  (`recovery-token` on the console), so nothing is lost meanwhile.
- To check: with no Ethernet cable at boot, granite-fw logged
  `ethernet bring-up failed: ESP_ERR_TIMEOUT` after the 10 s link wait
  and dropped the driver (`EspEth dropped`; heartbeat `link down`),
  although net.rs says a late cable is not an error. A cable plugged in
  later may need a reboot. Not yet tested with a cable.
- Laptop now has keepassxc and python-pyserial.

## 2026-12-08: remote from Denmark, flash-env skill for the laptop

- The user works remotely (Denmark), SSH into the workstation from
  192.168.64.254 (the bench LAN's gateway, NAT), so the RB5009
  (192.168.64.132) is NOT in their path: RB5009 changes cannot drop the
  session, only lose our own access over its ether1.
- **RB5009 metal provider: still blocked on the admin password** (empty
  password refused). Resume from "RB5009 metal provider" in
  docs/integration-metal-provider-handoff.md. Reset button (device-mode)
  and the USB stick need someone at the router.
- New project skill `flash-env` (.claude/skills/flash-env/SKILL.md) and
  `tools/check-flash-env.sh` (ac3245f, pushed): checks and fixes a
  machine to build and flash granite-fw (ESP32-C6, USB) and plane-fd
  (G070, ST-LINK); `--build` also builds both (first granite-fw build
  downloads ESP-IDF v5.5.5, do it on a good link). The laptop passes it
  (see above).
- **Workstation lacks clang21** (only llvm21-libs; libclang.so is 23).
  Builds work from cached bindings only; a clean granite-fw build would
  fail. Fix: `pacman -S clang21`, LIBCLANG_PATH=/usr/lib/llvm21/lib.
- **GPG signing over SSH breaks the session**: the pinentry (curses)
  opens on the user's SSH tty under Claude's TUI, times out, and leaves
  the terminal in mouse-reporting mode (garbled input; `reset` fixes
  it). Check `gpg-connect-agent 'KEYINFO --list' /bye` (cached = a 1 in
  the 7th field) before committing; if not cached, ask the user to
  unlock the key in a separate SSH session, or for an OK to commit
  unsigned. ac3245f was committed unsigned with the user's OK.
- (Settled in the laptop session above: the kdbx lives in forge
  granite/granite_cph01, key file out of git.) Was: committing
  `granite.enc.kdbx` (KeePass) to the repo.
  Fine if the master password is strong, any key file stays out of
  git, and the repo is private (not yet checked: `gh repo view
  delandtj/granite_controller --json visibility`). Location of the file
  not yet known. It could then hold the recovery tokens and the MQTT
  logins that are now copied by hand.


## Bench services on the workstation (temporary, remove when bench work ends)

Two systemd user units, both marked temporary in their unit files. Linger
is off, so they only run while the user is logged in.

- `granite-mqtt`: mosquitto, set up by `firmware/tools/mqtt-broker.sh`.
  Config, local CA, server cert and passwords in
  ~/.local/share/granite-mqtt/ (users/<name> holds each password).
  8883 TLS + password on all interfaces, 1883 anonymous on 127.0.0.1.
  Clients: granite-b4499b (controller-fd, 192.168.64.137, site bench,
  topics granite/bench/granite-b4499b/) and bench (host tools). The rev C
  board granite-cb374b was taken off on 2026-11-25; its user and
  retained topics are gone.
- `granite-view`: live view of every controller on that broker,
  http://127.0.0.1:8088/, `~/Granite/infra/tools/granite_view.py --rw`
  (read-only without --rw; --rw adds the command buttons). Reads the
  broker on 127.0.0.1:1883, prefix granite.

Watch raw: `mosquitto_sub -h 127.0.0.1 -v -t 'granite/#'`.
Remove: `systemctl --user disable --now granite-view granite-mqtt`, then
delete both files in ~/.config/systemd/user/ and, if nothing else needs
it, ~/.local/share/granite-mqtt/.

