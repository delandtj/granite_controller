# Handoff - granite-plane (updated 2026-12-10)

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

**Designing the PM rev C module (second pod's 48 modules)? Read
docs/pm-rev-c-handoff.md: why, the fixed interface, what to decide first.**

**Immersion frames (node / infra / end frame, plane carrier)? Read
docs/handoff-frames.md. 2026-11-27: frames now take 3 x 10 self-tapping
screws (no heat-set inserts), infra and end frames have flood openings,
production prints are with the contact.**

## 2026-12-10: controller bench on the road - probe, late-link fix

Goal: controller pod1-block1 (granite-b52b8f) on the laptop's lab
network with a DS18B20 probe. Done.

- **DS18B20 probe pinout** (controller-fd J4-J7, JST-PH 3p, from the
  netlist): pin 1 +3V3 = red, pin 2 OW_DATA = yellow, pin 3 GND =
  black. One probe on the bus, found at boot (`probes: 1 on the bus`).
  There is no console command for probe values; the count is only in
  the boot log, and readings go out over MQTT (off on this board).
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
- Optional: a console command to scan the probe bus and print
  readings, so bench checks do not need a reboot or MQTT.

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

## 2026-12-02: provider wishes, OTA, expanders still resetting

- **Open bench issue: the TCA6424A expanders still reset.** The plane
  log of 0x30 (read 2026-12-02, after the controller OTA) has
  `unit reset seen 0` and `unit reset seen 1` at the same plane time,
  twice: 56759480 ms and 77498430 ms (about 15.8 h and 21.5 h after the
  plane boot at `slot on 0 [3350 ms]`). The watcher of a57f5fc caught
  and undid both (config re-applied, nothing left wrongly on), so the
  2026-11-30 incident did not repeat - but its cause is not gone. Both
  units at once points at something shared (the 3V3 of the chain, the
  I2C segment, a transient on the plane), not at one board. User,
  2026-12-02: handling / moving the planes is sensitive, so the resets
  likely line up with the board being touched (compare 2026-11-30:
  moving node 1's motherboard tripped a slot via PGOOD loss). Suspect
  the chain contact first (3V3 and I2C between the units): a wiggle
  test on the chain connectors with the scope armed on a unit's 3V3
  and the expander RESET, then decide between a mechanical fix
  (retention, strain relief) and an electrical one (RC on RESET, more
  bulk on the unit 3V3). Next: put
  the scope (tools/sds_capture.py) on a unit's 3V3 and RESET with a
  trigger on a dip, and see whether the resets line up with anything
  on the bench (a cycle, the switch, mains). `unit reset seen` lines
  only reach the controller log when the plane log is read (on
  demand / on a latch), so poll `GET /api/v1/planes/0/log` to see
  new ones.
- Provider wishes (integration with my_provider_compute_metal):
  `GET /api/v1/jobs/<command id>` (7f78417), `last_job` no longer
  rewritten by the controller's own re-apply job (same), sim
  `cert_sha256` over the DER (same); book updated (85112dd); the
  proper fix is ADR 0008 (firmware/docs/adr, proposed): jobs and
  commands as explicit state machines.
- Off verbs on a rail that is already off now end `done` with no write
  and no `hard_cut` (they read `rail cut, no shutdown` before and
  wrote the slot off again).
- API token `metal` installed on granite-b4499b for the provider's
  bench tests (value given to the user, not stored here).
- Controller OTA pull 2026-12-02 (ota_1, `valid`), jobs route checked
  on the board with the `metal` token. The already-off fix is not on
  the board yet.

## 2026-11-30 / 12-01: trips renamed, expanders that reset mid-run

- Setup page (4e3cfb9): System card, Switch tab (`switch` / `switch2`
  plus a live card), login policy, per-plane log button, hidden banners
  no longer drawn. Assets 97.6 of the 100 KB budget: the next page
  feature needs budget or trimming. API gap: no route sets the switch
  login password (NVS only); the page says so. Book PDF rebuilt (188
  pages, site/book/, gitignored) with `python3 tools/book_pdf.py`.
- "OV latch" renamed `tripped` (c4318ea firmware, 3b04110 book). The
  slot latch has three sources (unit.py U3): module OV_KILL, the INA228
  power limit (reported as `power_limit` too) and the PGOOD-loss trip
  (Q6). Bench: moving node 1's bare motherboard and shorting the node 4
  port both tripped via PGOOD loss. The plane cannot tell OV_KILL from
  PGOOD loss, not even after the cut (the module is unpowered then and
  the poll is 50 ms). Book "A tripped slot" explains the three and how
  a module can overvolt (165a7d1). Wire bits, tags, Modbus numbers and
  `clear_latch` unchanged. Not done: a `cause` field on the trip event
  (needs a new wire field). User does not want a PGOOD deglitch: a
  static bench never tripped.
- Incident: at about 16:50 on 2026-11-30 both units' TCA6424As reset
  mid-run (plane `slot_on` for nodes 2-4, no command, no log line).
  Pins at defaults = every slot ON; the plane kept writing OFF into an
  output register that drove nothing, so `force_power_off` on node 1
  answered "rail cut" and changed nothing. Found by warm module coils
  (44 C, ~2 W idle per module) while the page said off. A plane reboot
  re-applied the intended state. Fixed:
  - a57f5fc plane-logic `expander_watch.rs`: the expander config is
    read back once a second per unit (~0.25 % of the bus), and at once
    when an intended-off slot shows PGD; a reset re-runs
    `configure_unit`. Log `unit reset seen <unit>`, `powered while off
    <slot>` after 1 s.
  - bdb85f2 granite-core: intended off with PGD for 1 s reports `on`
    plus fault `powered_while_off` (Modbus node-fault bit 7); a normal
    off with PGD lingering one poll stays `off`. sim fault
    `expander_reset`.
  - Controller OTA `valid`; core verified (probe-rs verify) to hold the
    current build, boot 4.
- Cause of the reset unknown: boards screwed down and the chain joint
  seated; the core only pulls EXP_RSTN on CTRL 0x4D, which the
  controller never sends; the core did not reset. Suspects: ESD or a
  coupled spike on EXP_RSTN (open drain, 10k pull-ups, bused, no
  filter) or a 3V3 dip on the chain. If it recurs, the new log gives
  the time. Next unit rev candidate: 100 nF on each expander /RESET.
- granite_view (~/Granite/infra, local repo, no remote): `clear_latch`
  button next to a node's `tripped` / `ov_latched` fault (532be50,
  8ae87eb).
- Front panel without a node: J2 pin 1 PWR_SW / 2 RST_SW are photoMOS
  to unit GND (10k pull-up to 3V3 and a scope), pin 3/4 PLED+/- an opto
  with 220 ohm on board (3.3 V in = lit; blink 200 ms..4 s = sleeping).
  A spare MCU as a fake host was offered, not built.

## 2026-11-29: site review, empty-slot guard, boot policy, flashed

- site/ (installer and operator book) reviewed against code, sources and
  ADRs (120 findings) and rewritten (13f5021). Controller power from the
  cores is marked open in the book: the core's isolated 12 V is designed
  for ~100 mA (1.2 W), the controller needs ~0.2 A. Settled by the user
  the same day: the controller is fed through the first core (book updated).
- Plane: ADR 0002 decision 7e (7962ff1). A slot whose module ID reads
  open or outside the ID table (+/-200 counts around each entry) is
  refused on (`not_present`) and, if running, cut after 3 successful bad
  reads (~1.1 s worst case); event `slot_id_fault`, SLOT bit 10.
  Plane-fd image now 53.9 KB (was 53.5; both over the 52 KB slot a
  bootloader would need, which only matters if one is ever added).
- Controller: a `force_off` that cut the rail stays intended off even
  when it ended `failed` (2478ddd); failed acks carry `rail_cut` /
  `hard_cut`; Modbus map lists fault bits 8 / 9 (9efc452).
- Boot policy vs intended-off (user, 2026-11-29): a 48 V cycle brought
  58-60 back on (re-apply cut them, then boot policy `on` switched them
  on again). Now the intended-off set wins: boot policy skips those nodes
  (log `boot policy on skipped, node N intended off`) (1acdaf6). Also:
  the re-apply no longer answers its own cut (500 ms hold after every
  finished job, 1f4ccd1); the plane sends slot_on / slot_off only on the
  rail's edge, not as a command echo (4536a72); node state carries
  `module_id_raw` and `id_fault` (f335956, not in Modbus: node block full).
- [x] Controller-fd OTA pull 2026-11-29 (master 8f7b5d1), `valid`.
  `module_id_raw` 2796-2832 on all four slots (22k nominal 2815, window
  +/-200): no slot near the 7e guard.
- [x] Bench core flashed over the pogo 2026-11-29 (master 8f7b5d1, boot
  count 2): 7e guard and the event change live; nodes kept their state
  (57 on, 58-60 off). First attempt failed with JtagGetIdcodeError until
  the pogo was reseated.
- [x] 2026-12-01: controller-fd OTA pull (master 2017a73: client
  tokens, switch read routes, node-to-port binding), `valid` on ota_0.
  Bench core flashed over the pogo (plane-fd with a57f5fc expander
  watch and the `tripped` rename; verify said the old image differed),
  reset with VDD kept: boot count 3, `confirmed`, no
  `intended_state_lost`, nodes 1 on / 2-4 off afterwards. First probe
  attempt JtagGetIdcodeError again until the pogo was reseated.
- [x] Core temperature (3036d75, 960fcb3, 26d5068): plane-fd reads the
  G070 sensor (TS_CAL1 / TS_CAL2 with VREFINT compensation); no reading
  is published as `temp_c: null`, not 0. Controller OTA (`valid`) and
  core flash (boot count 3) 2026-11-29: plane temp_c 29 C, slot sensors
  22-35 C. plane-fd is now `deny(unsafe_code)` with one allow for the
  calibration reads. Image 54.0 KB (54,016 B, link-mcp; re-measured later that day), over the 52 KB slot a
  bootloader would need (only matters if one is added). The pogo lost
  contact twice: reseat and hold it flat (a TC2030-CLIP would help).
- [ ] Check on the next 48 V cycle: 58-60 stay off, no duplicate
  slot_on / slot_off or extra power_off jobs.

## 2026-11-29 (afternoon): mains cycle verified, log level

- 48 V mains cycle with the new images: one intended_off_reapplied, one
  power_off job and one slot_off per node (58-60), boot policy turned on
  only node 57; 58-60 stayed off. Module IDs 2803-2821.
- Skipped boot policy is now a `warn` log line (f4c5669), so it shows at
  the default `sys.log_level` (`warn`: user prefers it over `info`, whose
  10 s heartbeats are not actionable). A saved `log_level` now applies
  at once (e0ddfc8; docs/mqtt.md already said "live"). Both on the bench
  controller by OTA, `valid`; bench back at `warn`.
- node57 stress (Ryzen 5 7640HS): CPU + memory ~65 W from the bus, with
  the GPU (glmark2) avg 68 / peak 76 W; package capped at ~45 W; module
  held 19 V through a 2 V input sag (bench XT60 leads ~0.9 ohm); audible
  singing under the bursty GPU load, load-induced. Controller logs,
  power and switch counters are meant for later anomaly detection.

## 2026-11-29 (evening): white-label naming, hero opt-out

- White label (user question, nothing decided): "Granite" stays the
  internal codename. Proposal: model codes as the product names - PC-48
  controller, PP-48 plane (in use), PM-19V-250W-B module (in use), PDU
  `kind` `pp48`; or a stone-themed name (Basalt, Slate, Fathom; no
  trademark check done). Where "granite" reaches a user today: device id
  / hostname (`granite-xxxxxx`), MQTT topic root `granite/`, web UI and
  setup titles, book title, OTA image file name, Home Assistant entity
  names. Crate names stay. Proposed: one build-time constant (or a
  config field) for the visible brand. Next step if wanted: inventory
  those strings with file:line, then decide.
- .claude/settings.json had been reset to an empty `enabledPlugins`, so
  hero skills loaded again; optout.py rerun and `hero-blueprint` added
  by hand (7396eb4). It is not in the hero-bundles marketplace, so the
  next /hero-skills-refresh (optout.py) drops that line again: fix
  optout.py to keep it, or find where hero-blueprint still loads from.
- Book server (`mdbook serve site -p 3000`) running for review fixes.

## 2026-11-29 (night): bench plane re-addressed to 0x30, intent clear

- Controller power settled (user): fed through the first core on the
  link; book updated (11199e4). Board connector drawings in the book,
  generated from the PCBs by tools/board_map_svg.py.
- Bench plane SW1 set all ON: plane 0x30, nodes 1-4 (was 0x37, 57-60).
  Node settings moved to 1-4 (boot_policy on, front_panel false), old
  entries gone; 2-4 power_off. Book: "Changing a plane's address" in
  commissioning/nodes.md.
- Dispatch refused every verb for an absent plane, so old intended-off
  ids (58-60) could not be cleared. Now a rail-on verb (`on`,
  `power_on`, `cycle`, `clear_latch`) on an absent node that is in the
  set takes it out and answers `cleared`, no plane job (c6394fd). OTA
  ota-1129d `valid`; 58-60 cleared on the bench, a second try is
  refused as before.
- granite-sim `first_boot_then_power_a_node_on` is flaky on master too
  (about 1 in 3-4 runs, alone): its `action_done` log-tail check races.
  Not fixed.

## 2026-11-29 (late): setup page, crash record, single-file book

Done, all on master (pushed up to fdab866; e57aa96 and this handoff
are local until the next push):

- Setup page (firmware/web) brought up to the current API (83a976a):
  node table on power/host, per-node settings keyed by id, rules with
  every source/verb, MQTT credentials, staged Modbus allow-list. The old
  Nodes editor would have wrecked the nodes section on Save. Checked
  against the sim with curl only (no browser here); look at it in a
  browser on the bench. Book chapter: site/src/operation/setup-page.md.
- Crash record, ADR 0007 (ee4c1b2, dfea8f8, e57aa96): panic hook into
  RTC no-init, NVS record + counters, /api/v1/crash (+ack/clear),
  status block, red banner, retained <base>/crash, Modbus IR 17-19 and
  fault bit 10, console `crash`. Bench-tested with the crash-test image
  (`cargo build --release --features crash-test`, console
  `crash test-panic` / `crash test-wdt`): both recorded correctly. The
  bench run found two bugs, fixed in e57aa96: USB/JTAG/reset-pin resets
  are now boot_reason `external` (planned, no record; opening the
  controller's USB console port resets the C6), and watchdog records
  keep cause/mtval 0 instead of the 0xa5a5a5a5 fill. Uptime-before is
  as fresh as the last 10 s heartbeat (null/0 for a crash right after
  boot). Bench controller: normal image, record cleared, USB still
  plugged in.
- Book: plane cabling SVG, plane_update has no effect (cores flashed
  over SWD), intended-off list wording (NVS, written on change only),
  Home Assistant moved out of the book into firmware/docs/home-assistant.md
  (the old rev C copy there was replaced).
- tools/book_single_html.py: the whole book as one self-contained HTML
  (site/book/granite-controller-book.html, gitignored), contents in a
  fixed left column. A PDF from it is the open follow-up (headless
  Chromium is in the local podman image mcr.microsoft.com/playwright).

Open:

- A node whose power LED is an SMD on the board (no PLED header) cannot
  use PWR safely: `on` presses on a running host, `off` hard-cuts. Left
  as is; keep its boot policy `leave`. Options: tap the LED pads,
  front_panel false, or power-draw host detection (firmware change).
- Plane core flash: the G070 image is ~54 KB, already over ADR 0002's
  52 KB ACTIVE slot, so A/B link updates do not fit on the G070. Keep
  G070 cores on SWD; link updates belong with the G0B1 core (256 KB).
- Page gaps (API only): switch/switch2, sys section, login policy,
  plane log.
- Flaky sim test first_boot_then_power_a_node_on (pre-existing).

Later that night (also pushed):

- Link counters: the discovery scan probes each empty address once and
  counts it as `scan probes / unanswered`, so `timeouts` on the console
  `link` line now means a present plane went quiet (it was 2/s of scan
  misses before, and the 3x retries held the link 420 ms every 10 s).
- READMEs and firmware docs re-synced with the code by three agents
  (firmware/README.md rewritten; plane-fd, sim, mcp2518fd, web,
  docs/mqtt.md, docs/switch.md corrected); stale code comments fixed;
  hot-and-hung scenario rewritten as a plane.
- Crash record only attaches a coredump that is new (CRC identity in
  NVS, 16ab319). Not yet seen on hardware in the stale case.

Known bench quirk, not chased: **the controller's USB console can wedge
it.** Opening /dev/ttyACM0 resets the C6 (USB Serial/JTAG reset on the
DTR/RTS pattern, boot_reason `external`). On 2026-11-29 a script that
opened/closed the port in a retry loop, then an `espflash reset` that
hung holding the port, left the controller half-alive (ping yes, MQTT
keepalive timeouts) for ~10 min until a task watchdog reset it; the PC
side then dropped its whole USB hub (fixed by rebinding xhci
0000:7b:00.0). Cause unproven: console output blocking was the guess,
but the IDF driver-mode write drops after one short blocking timeout.
In a frame nothing is on USB, so it only matters on the bench: open the
console once and keep it open, never script rapid open/close. The crash
record of that event (boot 76, count 1, unacked) wrongly carries the
earlier test dump (written before 16ab319); still on the record, clear it
when convenient.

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

## 2026-11-25 (late): node57 "powers off by itself" - controller bug, fixed

- Symptom: `on` for node57 (unit 0 slot A, no host cabled) brought the
  rail up and about 30 s later the slot went off, untouched. Same at
  every `on` since the plane's boot.
- Cause: the controller, not the slot. The plane flags
  `intended_state_lost` after a power loss, and node57 was in the
  controller's intended-off set (kept in NVS) from earlier `power_off`
  jobs. `on` with no host ends `sequence_failed` after the LED wait and
  the PWR press, and `note_intent` (granite-core plane/client.rs) only
  took a node out of the set when the job succeeded, so the intended-off
  re-apply saw the rail up and cut it at once (two `power_off` jobs of
  its own, `job-N` ids, right after the failure).
- Fixed in 8130df6: a rail-on verb (`on`, `power_on`, `cycle`,
  `clear_latch`) leaves the set whatever its outcome, as ADR 0004
  already said. Regression test: granite-sim tests/plane_client.rs
  `a_failed_on_still_takes_the_node_out_of_the_intended_off_set`.
- Flashed onto controller-fd granite-b4499b by OTA pull; image `valid`.
  Bench check: `on` -> `sequence_failed` after 30.3 s, rail stays up at
  48.1 V, no re-apply. The version still reads 0.1.0 (not bumped).
- So these shut-offs say nothing against slot A; its power-up latch and
  low empty-ID read (below) are still open.
- `on` vs `power_on`: on a slot without a host use `power_on` (rail
  only). `on` waits for the LED, presses PWR, fails and sets
  `NO_LED_AFTER_CYCLE` (the `cross_check` fault).
- OTA pull as done (http, not https: heap, firmware README section 6.3
  of docs/mqtt.md): `cargo build --release` in granite-fw;
  `espflash save-image --chip esp32c6
  target/riscv32imac-esp-espidf/release/granite-fw granite-fw.bin`;
  `python3 -m http.server 8099 --bind 192.168.64.99` in its folder;
  `mosquitto_pub -h 127.0.0.1 -t granite/bench/granite-b4499b/cmd -m
  '{"v":1,"id":"ota-x","action":"ota","args":{"url":"http://192.168.64.99:8099/granite-fw.bin","sha256":"..."}}'`;
  watch `.../event` for `verified`, then `pending_verify`, `valid`.
- Bench scope: Siglent SDS1202X-E on the LAN at 192.168.64.163;
  tools/sds_capture.py grabs screenshots and raw waveforms (single-shot
  and repeat modes for power-cycle runs; single shot not yet tried on
  a real trigger).

- [x] **Per-node "no front panel" setting** (user, 2026-11-25): nodes
  with no PWR / RST / LED cabled, that come up by themselves from the
  BIOS (power on after AC loss) once the rail is up. What exists does
  not cover them:
  - `led_sense = false` (granite-core node.rs NodeSettings) only cuts
    the LED wait to the settle time: `on` still presses PWR and still
    ends Failed with `NO_LED_AFTER_CYCLE` (plane-logic sequencer.rs,
    `Phase::WaitLight`). On a host that does have a front panel but
    powers on from the BIOS, that press shuts it down again.
  - `off` on such a node: the short press and the 5 s hold reach
    nothing, then `Phase::ConfirmDark` sees no light and finishes Ok -
    the result says off while the rail stays up and the host runs. Only
    escalation `cut` really turns it off.
  - `boot_policy = on` already brings the rail up once per plane boot,
    so with the new setting it gives "powers up at boot".
  - Decided (user): a `front_panel: bool` per node, and `off` on such a
    node reports a hard cut. Spec: firmware/docs/adr/0004, "Nodes
    without a front panel (2026-11-25)". Controller side only, the
    plane is unchanged.
  - **Done 2026-11-25** (granite-core, granite-fw, granite-sim; the
    plane and granite-proto untouched): `nodes[].front_panel`, default
    true; with `false` the verbs become rail-only plane commands
    (`on` -> enable on, `off` / `force_off` -> enable off reported as
    `hard_cut` with "rail cut, no shutdown (no front panel)", `cycle` ->
    off, 5 s, on as one controller job, `on_all` staggers and enables),
    `reset` and `press` are refused ("no front panel"), the host axis
    stays `unknown`, the LED cross-checks are dropped from faults / MQTT
    / Modbus / rules, and the flag is in `state.nodes[]` and on Modbus
    discrete input `300 + id - 1`. Not on the bench yet; the web UI
    still speaks the rev C payload, so its "Power off (hard cut)" label
    is still to do.

- [ ] **Unit 1 latched off with no load** (2026-11-25, evening). After a
  full bench power cycle all four slots came up, the controller
  re-applied OFF to all four (they were in the intended-off set), and at
  149.5 s plane uptime unit 1 reported `unit_hot_swap_latched_off` with
  every slot on it off. `unit_reset` (MQTT `"target":"plane7.unit1"`)
  brought it back at once; the unit and slot V / W read 0.0 for another
  ~25 s after the `done` (telemetry lag, not power: worth a look).
  What the latch means (plane-logic unit_latch.rs): U_PGD low for 500 ms
  while the core's own 48 V input is in range. With no load the
  LM5069-2 (uinput.py U207: 18.3 A limit, 75 W power limit, 10 ms fault
  timer, 160 ms insertion) has nothing to trip on, so the candidates are:
  - the unit's own input dropping out for more than ~340 ms (dropout +
    160 ms insertion > 500 ms) while the core's stays up: XT60 / chain
    contact, someone handling the unit;
  - the U_PGD reading wrong for 10 polls in a row (unit 1's TCA6424A,
    segment I2C);
  - a real LM5069 fault (current or power limit) - unlikely without load.
  No plane log: the controller does not read the plane's LOG block
  (TAG_LOG_LINE 0xA0, an 8-line ring; the latch writes "unit fault,
  hot-swap held off") and the STLink was not on the core.
  - [ ] Ask: was unit 1 or its cable touched about 2.5 min after the
    power-up?
  - [ ] Scope (tools/sds_capture.py --single --timeout none): CH1 unit 1
    VIN before the LM5069, CH2 U_PGD, trigger U_PGD falling, 50 ms/div,
    left armed across power cycles.
  - [ ] Controller: read the plane LOG block on an error event and
    publish it on `.../log`, so the next one says what the plane saw.

- [ ] **Module VIN sits at ~1.2 V with the slot off, every slot** (both
  units, all four slots read 1.2 V right after `power_off`; the 0.0 V on
  unit 1 later was the unit being latched off). The module side loads
  VIN with R13 200k + R14 6.34k (UVLO divider) and R17 47k into VAUX, so
  1.2 V needs only ~6-30 uA from somewhere. Hypotheses:
  - leakage from 48 V into that load: the slot pass FET's Idss, or the
    slot LM5069's SENSE / OUT pin currents while it holds the FET off;
  - back-feed from the unit's 3V3 pull-ups (unit.py R13 OV_KILL, R14
    PGOOD, 10k) into the module's VAUX. Less likely than first thought:
    the MCP65R46 open-drain output is rated for a pull-up up to 10 V
    independent of its 1.8-5.5 V supply, so it should have no diode to
    VDD. Only the meter can rule it out.
  Why it matters: at VIN 1.2 V the comparators' supply is below their
  1.8 V minimum, their outputs are undefined, and OV_KILL low sets the
  slot OV latch - which fits node58 and node60 latching at switch-off
  (three times tonight, always B slots). Switch-on blanking does not
  cover switch-off.
  - [ ] Meter, slot off: module VIN, VAUX (D4 cathode) and OV_KILL.
  - [ ] Meter, an empty slot off: OUT near 0 V -> back-feed through the
    module; floating higher -> leakage from 48 V.
  - [ ] Meter, a unit latched or held off (still on the chain): module
    VIN still ~1.2 V -> back-feed from 3V3.
  - Fix either way: whatever feeds it, the module comparators must not
    sit half-powered. Options: a bleed on the module input that holds
    VIN under ~0.5 V with the slot off (cost: standing loss when on, at
    48 V a 10k bleed is 0.23 W), or OV_KILL ignored by the slot latch
    while the slot is off (blank /PRE from the OFF line, the switch-off
    twin of the switch-on blanking).
  - Done in firmware (2026-11-25): the second option, as ADR 0002
    decision 7d (LCLR held while the slot is off), confirmed on the
    bench. The 1.2 V itself is still unexplained (meter checks above),
    and the hardware fix (`/CLR` or `/PRE` gated by the slot's OFF on
    the unit) is for the next unit revision. A bleed sized to hold VIN
    under 0.5 V needs only ~40-80k (30-60 mW on), not 10k.

## 2026-11-25: to do today

- Done: power-up OV latch clear (plane-logic power_up_clear, e8f6686
  on the core): after a full 48 V power cycle with two PM-19V-250W-B
  modules both slots come up ON, module VIN 48.1 V, class 5, no
  clear_latch needed (before: both ov_latched at 1.3 V, every power-up).
- Rev A modules (pm-19v-250w, two COILANKs): still ov_latched after
  the power-up clear on one unit; one slot later came on and drew
  0.3 A at 47.8 V (about 14 W) with no load, slot sensor 44 C; switched
  off by power_off. Too much for bad coil joints alone; open hypotheses:
  phase-to-phase circulating current, forced-continuous light-load
  mode, shoot-through, plus the coil land. **Decision (user): the
  first run of 6 blocks uses PM-19V-250W-B only (48 modules). Rev A is
  out until measured on the bench module holder (to order).** Keep
  LCLR_HOLD_MS at 50 ms: it works for -B and must not mask a faulty
  module.
- Switch-on blanking (d8dadaa, ADR 0002 decision 7c): a commanded `on`
  latched the slot on the bench, so every rail switch-on now holds LCLR
  for SWITCH_ON_BLANK_MS (100 ms). Flashed on the bench core 2026-11-25
  (evening): works for a slot that is not latched, but the B slots latch
  ~10 ms after every cut (module VIN floats at ~1.2 V), and 7c leaves an
  already latched slot alone, so `off` then `on` stayed latched three
  rounds out of three. Fixed by ADR 0002 decision 7d (LCLR held while a
  slot is off, 1678bbf), flashed the same evening: three rounds of `off`
  / `on` on nodes 58 and 60, no latch, back at 48.1 V every time. The
  bench core ran master at 7b90ef1 (boot count 3), and since 2026-11-26
  the INA228-capable image (below).
  Unit 0 slot A (node57) latched at two power-ups in a row with the
  power-up clear; it is also the slot whose empty ID read low this
  morning: suspect leakage / a fault on that slot (module swap pending).
- PM-19V-250W-B idle loss: about 2 W per module with the slot on and no
  load (unit current 0.1 A for two modules, coarse), coils about 45 C in
  air. By design: R12 sets the LM5116 to full synchronous (forced
  continuous), ~4.5 A p-p ripple at 252 kHz. About 100 W permanent for
  6 blocks. Candidate for the next module order: diode emulation at
  light load via DEMB / R12 (check the LM5116 datasheet). No change for
  the first run (user).
  - Why the coils run warm with no load: in forced continuous the
    ripple swings around 0 A, ~1.3 A rms, so copper is only tens of mW;
    it is core loss in the metal-dust core, which follows the ripple and
    not the load (the doc assumed ~0.4 W at 5 A p-p with no maker
    curve). The same loss is there at full load, plus ~1.8 W copper.
    The slot `temp` in the state is the unit-board slot sensor, not the
    coil: measure the coil itself (IR or thermocouple on L1's top).
  - **Parked (user, 2026-11-26): the current setup works, R12 stays 10k.**
    Forced continuous is proven on the bench, sinks current on a load
    release (which protects the 0.8 V margin to OV_KILL at worst case),
    and its ~2 W per module is harmless in the fluid. Cost of keeping it:
    ~100 W for 6 blocks, ~875 kWh a year. Diode emulation only pays for
    nodes below ~44 W and needs the overshoot proven first. Everything
    below is kept for if it is ever picked up again.
  - Parked: **Bench rework, one module: R12 10k -> 0R.** Datasheet (SNVS499I,
    DEMB): a resistor lets the DEMB bias current lift the pin after soft
    start (fully synchronous); 0 ohm to CSG keeps diode emulation at all
    times. R12 is 0402 on the module's **B side** (faces the unit board,
    so the module comes off): 16 mm in from the input end (VIN / input
    GND screws), on the long centre line, under U1; C17 2.6 mm towards
    the input end, R3 ~2 mm towards the output end (pcb: R12 at 116.0,
    111.0; outline 100..158.4 x 100..122.9). Check U1 pin 11 (DEMB) to
    pin 13 (CSG) reads ~0 ohm at the IC pins. Tie-on tag "DE, R12 = 0R".
    Do it on node59 (slot 7.2) and keep node60 (7.3, same unit) stock as
    the reference; after the 7d plane flash, so a switch-off latch does
    not muddy the numbers.
  - Parked: measure, reworked vs stock: idle slot W and unit 1 input current;
    coil top temperature after 15-20 min at no load; VOUT at no load
    (AC, expect pulse-skipping bursts, listen for audible noise); and
    **load-release overshoot**: VOUT DC with offset, 10 A -> 0 step,
    `tools/sds_capture.py --single --repeat 20`, peak against OV_KILL
    (20.83 V nominal, **19.83 V worst case**). Also small steps at light
    load (DCM changes the loop gain: ringing).
  - If it passes it is **BOM only** for the next order: R12 10k (C25744)
    -> 0R 0402 (e.g. C17168, check stock), same footprint, Gerbers
    unchanged; R12 joins R3 on the existing 0R line (C17168, no new
    part). Change power/pm-19v-250w-b/tools/gensch.py:188 and the
    soft-start note in docs/pm-19v-250w-b.md 4.8. If the overshoot is
    too close to the OV threshold it becomes more output capacitance or
    a higher OV_KILL divider (still BOM lines, no copper).

- [ ] `cross_check` on both slots with no node and no front-panel
  cable: **not** the LED sense. The opto is a TLP291 (unit.py U8 /
  U58): the host's LED+ drives its LED through R21 220R, the collector
  is the expander's A_LED / B_LED with a 47k pull-up to 3V3 and the
  emitter is GND, so an open cable passes no current, the opto is dark
  and the line reads **high** = "no light". The firmware inverts it in
  the right direction (`poll.rs`: `lit = !get_input(In::Led)`), and
  `LED_AT_ZERO_CURRENT` / `LED_WHILE_OFF` both need `shows_light()`,
  i.e. `LedMode != Off`, which a line that never goes low cannot
  produce. Tests pin this (plane-logic/tests/led_sense.rs). Open cable
  and "host LED off" are the same reading, which is the right answer:
  neither shows light.
  What is left is `NO_LED_AFTER_CYCLE`, the third bit of SLOT 0x2C: any
  `power_on` / `power_cycle` on a slot with no host waits out its LED
  timeout, presses PWR, waits again and sets it - and nothing clears it
  except a later wait that does see light, or the unit going away. So
  it survives the slot being switched off again and a slot that will
  never have a host keeps it for ever, which is what "cross_check while
  the slot was off" looks like. `host: "unknown"` with the rail off is
  by design (granite-core `HostState::Unknown`: "the rail is off, the
  LED is not trusted, or there is no data").
  - [ ] Confirm on the bench: read the node's SLOT 0x2C and check it is
    only the "no LED after a power-cycle" bit, and that it appeared
    after a `power_on` and not before.
  - [ ] Then decide: should `NO_LED_AFTER_CYCLE` clear when the slot is
    commanded off, or when the module goes away, instead of only on a
    cycle that sees light? Leaving it sticky means every empty-slot
    `power_on` on a pod leaves a permanent fault flag. Not changed
    without a decision - it is a reporting contract (ADR 0003 SLOT
    0x2C, controller `faults`).
- [ ] ba13f36 (empty-slot ID threshold) is on the bench core since the
  2026-11-25 evening flash; still to check: slot A of an empty unit must
  read class 0 (all four slots had modules, so not tried).
  Measure both slots' ID pins (about 3.3 V empty) to see how far under
  full scale slot A sits.
- [ ] G0B1CCT6 for the second order (ADR 0006 decision 6, same
  footprint, MCP2518FD U5 and its 40 MHz crystal not fitted):
  - [ ] LCSC stock of STM32G0B1CCT6 now (45 on 2026-11-04, none of
    the other LQFP-48 G0B1s).
  - [ ] G0B1 assembly variant in power/pp-48-core-fd/pcbkit.toml
    (G0B1CCT6 in place of the G070, U5 and the crystal DNP).
  - [ ] ADR 0002 flash layout for 256 KB: the link-fdcan image is
    52.9 KB (45.8 text + 7.1 rodata), already over the 52 KB ACTIVE
    slot of the 128 KB layout.
  - [ ] plane-boot (embassy-boot-stm32) against the G0B1 first, then
    update_store.rs on embassy-boot's FirmwareUpdater, so cores are
    updated over the link. G070 cores (batch 1) stay on SWD.

## 2026-11-25: core-fd next rev - programming access

Flashing the first core showed that neither SWD connector takes a probe
without an adapter: J5 (TC2030) needs the Tag-Connect cable and a 1.27
mm breakout, J6 has 1.27 mm pins that 2.54 mm jumper wires do not fit.
An nRF54L15-DK's on-board J-Link (Debug out, P19) was tried as a
stand-in: no target response, and connecting the core reset the kit's
J-Link and hung the PC's USB controller (P19 VTG is a 1.8 V domain;
suspected back-feed from the core's 3V3, not proven).

**First core flashed, first CAN FD link up (2026-11-25).** EEmaker
STLink-V2.1 (0483:374b, labels SDO = SWDIO, SCK = SWCLK, its 3V3 pin
is an output and back-fed the core until removed) on J5 through the cut
TC2030-CTX-NL. DEV_ID 0x20016460 (STM32G07x, rev 0x2001). plane-fd
from 813d05c flashed and verified; log: address 0x37 from SW1, units
0b0000, MCP2518FD up, node 7. Link ribbon to controller-fd J15: the
controller lists plane 7 (address 55), firmware 0.1.0 confirmed, bus
47.8 V, no units. temp_c reads 0 (no unit, so no sensor yet). Steps and
probe labels in site/src/commissioning/flash-core.md.

For the next core-fd revision (not part of the December reorder, which
stays unchanged unless decided otherwise):

- [ ] Add a 1x5 2.54 mm SWD header, holes only (DNP): 3V3, SWDIO,
  SWCLK, GND, NRST. About 13 x 3 mm. Any probe connects with jumper
  wires or a pressed-in pin strip. J5 and J6 stay.
- [ ] Test pads for USART2, PA2 (TX) and PA3 (RX), both unconnected
  today, plus GND. A blank STM32G070 boots its ROM bootloader (empty
  flash check), so a 3.3 V USB-serial adapter can flash a core without
  an SWD probe. USART1 (PA9 / PA10) is not an option: it is I2C2 to U6
  (SCL2 / SDA2).
- [ ] Test pads for BOOT0 (PA14, shared with SWCLK) and NRST, to force
  the ROM bootloader on a core whose image is broken. Only works once
  nBOOT_SEL is cleared in the option bytes (factory default: the pin is
  ignored and nBOOT0 decides), so the image or the first flash would
  have to set that.

## 2026-11-23: FD batch 1 on the bench - controller-fd flashed, core next

Batch 1 boards are in hand. Work done on a second PC (not the usual
build machine); nothing below changed copper or schematics.

- **controller-fd (granite-b4499b, MAC d4:05:92:b4:49:9b) flashed and
  booted** with the default `link-canfd` image (ota_0, valid), on USB
  power only. First hardware run of the FD controller:
  - W5500 link up, DHCP 192.168.8.151, mDNS, https 443.
  - MCP2518FD answers on SPI at 10 MHz (nCS GPIO2, nINT GPIO3),
    TCAN1044V STB low. No plane on the bus yet, so no CAN frame has
    been exchanged.
  - TMP1075 at 0x48 on LP I2C (GPIO6/7); ESP-IDF prints its generic
    pull-up warning there. 1-wire up, 0 probes (none fitted).
  - VIN 0 mV (`outside 10000..14000 mV` warning): expected on USB.
  - Admin password not set, no fleet key yet. The recovery token was
    printed at first boot and is with the user, not in the repo.
- **Fleet key, next**: the user wants the key pair from the home box.
  Either paste `fleet-recovery.pub` on the Security page (after
  `set-password`), or rebuild with `FLEET_RECOVERY_PUBKEY` and reflash;
  a built-in key is only taken while none is stored (identity.rs), which
  is the case on this board now.
- **granite-fw toolchain** (649cf61, pushed): nightly pinned to
  nightly-2026-10-08 (later nightlies break std or rustc for espidf);
  bindgen needs libclang 21 (`LIBCLANG_PATH=/usr/lib/llvm21/lib`, Arch
  clang21), libclang 23 makes `struct _reent` opaque. Details in
  firmware/README.md, "Toolchain install". The usual build machine
  probably never hit the libclang one through an espup symlink.
- **Core on the lab supply (31 V max)**: everything on core-fd runs from
  VIN through two regulators with UVLO dividers near 30 V: U1 LM5164
  (R3 1M / R4 52.3k, on ~30.2 V typ, off ~28 V) and U2 LM5018 Fly-Buck
  (R10 100k / R11 4.22k, on ~30.3 V typ, off ~28.3 V). Worst-case
  turn-on with threshold and 1 % tolerances ~31.7-31.8 V, so 31 V
  starts a typical board with ~0.8 V margin, not guaranteed. Bench-only
  fallback if a board does not start: stack 2.2M on R3 and 220k on R10
  (both on ~21 V); remove before 48 V. Units do not switch slots below
  41.3 V (batch 1 UVLO), so the lab supply tests core, link and unit
  logic, not module power.
- **The link carries no power toward the core**: AUX_12V flows core ->
  controller (D10 OR diode, isolated LINK_GND domain); the controller
  on USB puts nothing on it. Core needs VIN on its XT30.
- **plane-fd (core image) builds** on stable, `link-mcp` default:
  50.2 KB text, 7.9 KB RAM of 128 / 36 KB; clippy clean. Not flashed:
  SWD probe is at home. J6 (fitted) is the ARM 10-pin 1.27 mm Cortex
  header; J5 is a TC2030-NL Tag-Connect footprint (pads only). User has
  an ST-LINK/V2 and some V3s (to check) and a Tag-Connect cable (type
  to check: CTX = 10-pin 1.27, IDC = 6-pin 2.54). probe-rs 0.32.0
  installed from the Arch repos; its packaged udev rules (69-probe-rs,
  uaccess) cover all ST-Link variants. Flash: `cd firmware/plane-fd &&
  cargo run --release` with the core on VIN.
- **PM module (rev A pm-19v-250w, two coils) L1 / L2 not wetted**: the
  APS1510M220F coils lift off by hand. Likely causes: both pads tied by
  via fields into inner copper (heat sink), the XAL1510 land is smaller
  than COILANK's own (3.18 x 13.2 vs 4.5 x 15.0 mm), and the joint is
  entirely under the body (pads end at +-6.9 mm, body at +-7.7 mm), so
  no iron access and no visible fillet. Not yet known: solder left on
  the pads or bare copper, and whether every coil on every module. If
  systematic, photograph and raise with JLC.
  - Rework plan given: board suspended (two-sided, not on a hotplate
    surface) over a bottom preheat ~120 C, wick and re-tin pads and
    terminals with Sn63/Pb37 and gel flux, hot air on the coil body, a
    scrap of Sn63 at the pad edge as the temperature indicator (no
    surface thermometer on hand), DCR check ~16 mOhm pad to pad. Bottom
    parts under the coils (LTC7810, BSC070s, C24 7360 polymer) are held
    by surface tension if they reflow; keep the board level.
  - **Next rev, both PM boards** (pm-19v-250w-b has the same land with
    APS1510M100F): COILANK's land (4.5 x 15.0 pads, 6.0 gap) with pad
    beyond the body, and reconsider direct vias under the pads.

Next steps:
1. Fleet key onto the controller (Security page or built-in, above).
2. At home: identify the probe and cable, core on 31 V, flash plane-fd,
   then controller + core over the link (first CAN FD traffic; `link` on
   the controller console shows the counters).
3. PM coil rework once the pad side has been looked at.

## 2026-11-19: open item - MQTT measurements are not stored

Not addressed yet, noted only.

- The controller publishes to the bench broker (mosquitto, systemd user
  unit granite-mqtt, temporary) under granite/bench/<device>/. MQTT is
  transport, not history: the broker runs with `persistence false` and
  keeps only the last retained `status` and `state` in memory. `event`,
  `log`, `ack` and `switch/counters` are not retained; with no
  subscriber they are gone. Today nothing records the measurements.
- Candidate: vector.dev. It has an `mqtt` source (beta, best-effort
  delivery, no acks; options host / port / topic / user / password /
  tls with client cert) and an `mqtt` sink. Wildcard topics and QoS are
  not documented, `granite/#` is likely fine but untested. Vector only
  moves data, so it needs a storing sink behind it: mqtt -> remap
  (parse_json, keep topic) -> optional log_to_metric (vin_v, temps,
  counters) -> file / InfluxDB / Prometheus remote-write
  (VictoriaMetrics) / ClickHouse / Loki.
- Alternatives: Telegraf mqtt_consumer -> InfluxDB, or the Home
  Assistant recorder (firmware/docs/home-assistant.md). For the bench
  alone, `mosquitto_sub -v` into a timestamped file would do.
- Decide where the broker and the recorder live past the bench; the
  current broker is meant to be removed when bench work is done.

## 2026-11-18: fault-case pass on unit-fd done, UVLO divider changed

Desk pass of plan step 1 (below), against the generator blocks and the
datasheets (LM5069, INA237, SN74LVC1G74, TCA6424A, MCP65R46). No copper
change found. Scratch arithmetic was not kept in the repo.

- **UVLO was 3 V higher than documented.** The LM5069's 21 uA sink is on
  below the threshold, so 2.5 V x (R1 + R2) / R2 is the turn-OFF point
  and the hysteresis adds to turn-on. With 143k / 10k: off 38.25 V, on
  41.25 V nominal (on 38.5-44.2 V, off 36.8-39.9 V over tolerance, 1 %
  resistors assumed). The comments said on 38.3 / off 35.3. Harmless at
  48 V; a bus trimmed to 42 V might not start every board.
  - Source now: R4 / R54 / R234 10k -> 11k (C25749, 0402WGF1102TCE; not
    checked whether JLC lists it as basic): off 35.0 V (33.7-36.5), on
    38.0 V (35.4-40.9), next to the module's own 38.5 on / 35.2 off.
    Values, LCSC and descriptions only: unit.py, uinput.py, draw.py
    BASIC, regenerated sheets, board fields. ERC 0, parity 0, DRC 15 as
    before. For the second order; FD batch 1 keeps 10k.
  - **Batch 1 bench: expect about 41.3 V rising, 38.3 V falling.**
  - power/pp-48 (rev D, not ordered) has the same divider and the same
    wrong comment; not touched.
- OVLO (124k / 4.99k): off 64.6 V (60.9-68.6), back on 62.0 V. Left as
  is: a 1 % divider does not fit between a 56 V bus and the TVS (66.7 V
  min). D201 is ahead of the hot-swap, so the supply's own OVP has to
  sit below about 65 V.
- OV_KILL latch: fails safe with 3V3 present. /PRE low wins over /CLR, a
  glitch on OVK is a nuisance trip, trip to gate-off about 40-90 us
  (FET Qg assumed 60-120 nC). An open J3 contact defeats it
  (pm-interface.md).
- **To watch at first power-up: false PGOOD-loss trip.** The module's
  comparators run from VAUX, about 2.3 ms to the MCP65R46's 1.8 V
  minimum; the slot's PGD is high after 0.3-1 ms. If the module's
  open-drain PGOOD floats (reads good through R14) before VAUX is up and
  then drops, U10 has armed and the slot latches off at every start.
  The output state below 1.8 V is not specified. If seen: firmware holds
  DISARM during slot start, or clears with LCLR after the first PGOOD.
- Module output shorted to its input: nothing on the unit overstressed,
  nothing back onto the bus, node peak estimated 21-25 V before the slot
  opens. Detection is the module's OV_KILL only. Bench test 6 covers it.
- Loss of 3V3 with the bus live: no back-powering path (all 48 V-side
  signals into 3V3 logic are open drain). Slots and unit stay on, the
  OV latch and the PGOOD-loss trip are unpowered: ADR 0005 decision 5.
  One shorted 3V3 takes supervision off all four units of that core.
- Surge: INA237 inputs are 85 V abs max, the TVS clamps at 96.8 V. Add
  a VIN probe at D201 to bench test 6.
- Not verified: resistor tolerance, TVS and 2N7002 numbers (repo text),
  ISO1044 with side 1 unpowered, the node converter's input abs max.
- Doc slips fixed: gensch.py said INA238 (fitted: INA237), U_OFF
  pull-down is R214 not R14 (uinput.py, ADR 0005). ADR 0005 still says
  INA238 in its older decisions (substitution noted at its top).

## 2026-11-12: unit-fd desk review done, plan up to the second order

Where we are: FD batch 1 (tag `fd-batch1`: controller-fd, core-fd,
unit-fd, PM modules rev A and -B) is at JLC, nothing has arrived, nothing
is measured. Target: 12 frames of 8 nodes (48 units, 96 modules) in the
first week of December 2026, so a second order is needed on top of
batch 1.

### What the desk review of pp-48-unit-fd found (2026-11-11 / 12)

- Layout / EMI: no layout problem. Open is the modules' input ripple,
  which the unit passes unfiltered (model: about 0.8 V p-p at 252 kHz,
  power/pp-48-fd/tools/unit_ripple.py). Plan with probe points and
  limits: docs/unit-fd-emi-bench-plan.md, tests 1 to 5. C201 (47 uF
  electrolytic) may run warm from ripple; user: live with it, test 2
  measures it.
- Current and heat at 14 A (DC drop solver, scratch only, not in the
  repo): about 4 W per unit, hottest copper the VIN pour on F between
  the XT60 and the shunts (0.8 W, 4 mohm). No room to widen it; 2 oz
  outer copper is at the edge of JLC's rules. Left as is until a
  temperature reading says otherwise.
- **Hot-swap FETs fail on a short** (ADR 0005 decision 3a): the fitted
  BSC070N10NS5 (slots, Q1 / Q51) and BSC040N10NS5 (unit input, Q202 /
  Q203) are far outside their SOA when the LM5069 holds them in power
  limit. Normal running and switch-on are fine. Hot-plug never happens
  (user: frames are assembled before the tank is filled), so the case
  is a module input short while running: on batch 1 boards the slot FET
  is expected to fail conducting, and the fault ends outside the board.
- Fix, in the source since 8ea080a: ISC035N10NM5LF2 (JLC C22408528,
  extended, 58 in stock on 2026-11-12, about 5.4 USD at 100) in all four
  positions. Same footprint: no copper change, BOM lines only. Rotation
  entry added to pcbkit.toml (3b2d3ac), assumed 270 as the old parts,
  not fitted: check the four FETs in JLC's placement preview.
- Not settled at the desk: on a dead short the slot and unit breakers
  race (1 to 2 us); the unit may trip with the slot. Bench plan test 6.
- Protection outside the fluid: open (ADR 0005 open questions). Per
  unit rejected by the user (24 devices per 48-node pod); per frame
  (63 A, 80 V DC) described, not taken: feeds through the pod wall are
  costly. The fewer devices outside, the more the FETs matter.
- fab-archive/fd-batch1 now also holds the two PM module sets
  (7995862), regenerated here. -B's Q3 was placed with a scratch copy
  of pcbkit: pcbkit da29f15 (bottom-side offsets) is unpushed on the
  portable. User will set the uploaded files aside on the portable;
  if they differ, they win.

### Plan from here

Each step gates the next. Dates are the user's to set; the second order
is the one with a deadline.

1. **Now, at the desk** (no boards needed)
   - [x] Decide the second order's FET variant: **slot-only** (user,
     2026-11-26, the order date wins): Q1 / Q51 linear FET, Q202 /
     Q203 stay BSC040N10NS5, in uinput.py and the board. Order sheet and
     the three fab sets: fab-archive/fd-batch2 (5 controllers, 10 cores,
     30 units, 50 -B modules; batch 1 boards stay for development).
   - [x] **FD batch 2 BOM substitutions** (user, 2026-11-26; the batch 1
     parts ran out at JLC, each replacement checked by datasheet).
     controller-fd U5 TMP1075DR -> TMP75AIDR (C30389). core-fd U1
     LM5164DDAR -> DDAT (C2071198), R25 / R26 60.4R -> C245987.
     unit-fd: Q1 / Q51 -> TI CSD19532Q5B (C473333) with the slot timer
     cap C1 / C51 220n -> 100n (C14663, fault 4.7 ms, insertion 73 ms:
     ADR 0005 3a), U2 / U52 / U208 INA237AIDGSR -> INA228AIDGSR
     (C2887910, pin-compatible; the plane firmware side is a separate
     job, and the INA237 name is still all over docs/ and firmware/),
     J301 -> HCTL PZ254-2-07-W-8.5 (C2894987), J3 / J53 -> Hong Cheng
     HC-PM127-4.3H-2x3PS-02A (C42163098, the second source of
     docs/pm-interface.md), R301 / R302 -> C245987. No copper change on
     any board; same footprints; new pcbkit.toml rotation entries by
     analogy with the parts they replace (assumed, check in JLC's
     preview). ERC 0 and DRC as before on all three; the three fab sets
     are in fab-archive/fd-batch2, PM-19V-250W-B reuses the batch 1 set.
   - [x] Plane firmware for the INA228 (5cb6a8a, merged e13dd58): each
     monitor's DEVICE_ID picks INA238/237 or INA228 scaling (INA228:
     CURRENT_LSB 0.5 mA, SHUNT_CAL 22938 slot / 19661 unit), so batch 1
     and batch 2 units mix on one plane; sim tests check both report the
     same V / A / W / C and trip the power limit at the same watt.
     controller-fd: one-byte CFG write so a TMP75 at U5 is not put in
     shutdown (4b53035). The plane image (SWD, pogo) must be on every
     core before a batch 2 unit is used; the controller image goes by
     OTA.
   - [x] **Bench core flashed with the INA228-capable plane image**
     (2026-11-26, plane-fd from master 66ae2fe / 2d49b23, no firmware
     change after e13dd58; probe-rs download + reset over the pogo).
     Boot count 4, a reset with VDD kept: nothing lost, all four slots
     back on. Readings unchanged against the previous image (units
     48.1 V / 0.1 A / 4 W, slots 48.1 V / 2 W, 34-42 C), and the log
     ring has no "ina device id unknown" line: the six INA237s of the
     batch 1 units were recognised by DEVICE_ID and took the INA238
     path. The INA228 path itself is untested on hardware until batch 2
     units arrive (readings against a meter).
   - [ ] Controller-fd still runs the image without the TMP75 CFG write
     (harmless on its TMP1075); OTA it with the next controller update.
   - JLC stock re-checked 2026-11-26 against the final fd-batch2 files
     at 5 / 10 / 30 / 50: every line in stock; tightest C623510
     MCP65R46-2.4 (PM-B U2 / U3), 115 for 100.
   - Known flaky: granite-sim tests/flow.rs
     `first_boot_then_power_a_node_on` (wall clock) fails under a fully
     parallel `cargo test` on a loaded machine, passes alone (5/5);
     same at f0769cd, not from the INA228 work.
   - [x] Fault-case pass on the unit as routed (UVLO / OVLO with
     tolerances, OV_KILL latch, module output shorted to input, loss
     of 3V3 with the bus live). The one desk check that could still
     change copper, so before the order.
   - [ ] Optional: sense Kelvin taps (INA237, LM5069), buildability.
   - [ ] Portable: push pcbkit (da29f15), compare -B's Q3 CPL line
     ("Q3","153.9459mm","-109.7097mm","Bottom","180").
   - [ ] User: what supply feeds a pod and how 48 V enters the tank;
     decides what protection outside the fluid is possible.
2. **Batch 1 arrives: power-up** (one unit, core, controller, in air)
   - [ ] Visual, then 48 V from a current-limited bench supply, no
     modules: 3V3, UVLO threshold, unit and slot hot-swaps switch,
     INA237s read, CAN link up (STATUS 0x1D counters).
   - [ ] One module, then two, stepped to full load (13.2 A at 19 V).
3. **Measure** (docs/unit-fd-emi-bench-plan.md)
   - [ ] Tests 1 to 5: ripple, C201 temperature, latch inputs steady
     and through transients, CAN counters over hours, INA237 readings.
   - [ ] Temperature of the VIN pour and the shunts at full load.
   - [ ] Fill in "Results" in the bench plan.
4. **Short test** (bench plan test 6)
   - [ ] Fit ISC035N10NM5LF2 by hand on one batch 1 unit (4 parts from
     a distributor), then soft short, dead short with the other slot
     loaded, dead short with it idle. On an unmodified board the test
     is expected to destroy the FETs.
   - [ ] Outcome decides: FET confirmed or not; whether the unit trips
     with the slot (then more VBUS capacitance or an inductor per slot,
     a copper change).
5. **Go / no-go for the second order**
   - Go as is (BOM change only) when: tests 1 to 5 pass, the short
     test passes with the new FET, the fault-case pass found nothing.
   - Copper change first when: test 3 fails (VBUS ceramics per slot),
     test 6 shows the unit tripping and that is not acceptable, or the
     VIN pour runs hot.
   - If the December date does not allow waiting for 2 to 4: order
     with the BOM change only and accept that it is unproven; say so
     in the order notes here.
6. **Re-fab**
   - [x] `pcbkit jlcfab` for pp-48-unit-fd from master (not the
     archived set: that is the old BOM). ERC / parity / DRC as before
     (DRC 15 known). Check the FET rotation in JLC's preview.
   - [x] controller-fd and core-fd: own sets in fab-archive/fd-batch2
     (the 2026-11-26 substitutions; Gerbers and drill identical to
     batch 1 apart from the header dates). PM modules: reorder
     fab-archive/fd-batch1/pm-19v-250w-b unchanged.
   - [ ] Tag the source and add the set under fab-archive/ as a new
     batch directory.
7. **Batch 1 boards**
   - [ ] Decide the rework: slot FETs only (2 per unit, 48 for 24
     units, by hand) is the minimum that makes a node short stay on
     its node. Without it they run, and a short costs the unit and
     possibly dirties the fluid.
8. **Pod**
   - [ ] Protection outside the fluid as decided in 1.
   - [ ] Frames assembled and checked before filling; first power-up
     frame by frame if the cabling allows it.

Repo: master is ahead of origin by the commits of 2026-11-11 / 12 (this
one included), not pushed. Uncommitted and not mine:
power/pp-48-unit-fd/pp-48-unit-fd.kicad_pro (net class entries, as
KiCad rewrites them).

## 2026-11-09: JLC order review, CAN pair impedance

- LCSC fixes (JLC engineering questions on the FD orders): unit-fd
  R19 / R20 / R69 / R70 270R 0402 were C22775 (a 100R 0603) ->
  C25099; core-fd D3 / D4 / D5 on 0603 pads were C2297 (KT-0805G) ->
  C12624 (KT-0603G). Generator table fixed. The old pp-48-unit /
  pp-48-core still carry the wrong numbers (going to the attic).
  Reproduction orders take these.
- Link nets renamed CANH / CANL -> CAN_P / CAN_N on core-fd and unit-fd
  (link.py is shared), so KiCad sees a differential pair. The ISO1044
  symbol pins keep their names. controller-fd (gen_canlink.py) still
  says CANH / CANL.
- unit-fd: net class CAN (CAN_P / CAN_N) with tuning profile CAN_DIFF
  (differential, 120 ohm target, 0.2 mm / 0.6 mm gap, F over In1, B over
  In2); rule "link to bus" covers LINK and CAN. Routed pair computed
  126 ohm differential (124-130 over mask / er), end runs ~132:
  tools/xsec.py + tools/can_impedance.py (2D field solver, uv run with
  scipy). Termination stubs narrowed 0.3 -> 0.2 mm. DRC: the known 13
  plus 2 diff_pair_gap warnings for the 10 mm end runs, where the pair
  spreads to the 2.54 mm connector pins (by design).

## 2026-11-05: schematics readable, generators own the layout

State: master = origin/master (1c622f8 before this handoff commit), tree
clean.

- Decisions (user):
  - ADR 0007 (core 48 V from unit 1 over the chain) Rejected: shared
    power on every unit, unit 1's XT60 a single point. The core keeps
    its own XT30 (1e05c8d).
  - First batch is the CAN FD generation; rev D fab sets stay ready,
    unordered. Firmware builds one plane link per image (`link-canfd`
    / `link-i2c`, OTA guard on the link kind): ADR 0006 component 7
    (01e142e).
- Schematics, all four plane boards (core, unit, core-fd, unit-fd):
  bypass caps at the pins they decouple, local nets wired instead of
  joined by labels, no overlapping text, title comments inside the frame
  (pp-48-core comment 1 said RS-485; rev D is isolated I2C). Labels kept
  only for nets that leave a sheet or cross a part (core: SPI / MCP_CS /
  MCP_INT between U3 and U5, ADR0-2, NRST, PRESS_EN). R29 has R28's DNP
  description. Netlists identical throughout, ERC 0.
- The generators own that layout (ADR 0002: edit the Python, never the
  .kicad_sch): power/pp-48/tools (rev D, 8a94449) and power/pp-48-fd/tools
  (FD, 1c622f8) reproduce the improved sheets, regenerate deterministic.
  New lint in sch/draw.py finish(): Reference / Value / heading texts may
  not overlap texts, labels, power symbols, bodies or wires; no text past
  the frame; a bypass cap (rail to ground) sits within 10.16 mm of a part
  pin on its rail or is wired to one; `bulk=True` opts out.
  - The two copies differ: wired limit 30.48 mm (rev D) vs 50.8 mm of
    wire (FD); rev D marks core C1 / C2, unit C201 / C202 bulk, FD none.
    Align when next touched.
  - Core rev D DRC parity: 1 item, R29's new description is not on the
    board (sync the board before regenerating rev D fab outputs).
- Explained for the record: the unit slot logic (per slot Q1 the power
  FET; Q2 OFF, Q3 latch -> UVLO; Q4 latch clear; Q5 RUN off; Q8 + Q9
  arm on PG and PGD; Q6 PG loss when armed -> OV_KILL; Q7 DISARM), see
  ADR 0003; core R28 / R29 DNP because the controller carries the I2C
  pull-ups.
- Next:
  - SixUnited answer -> R18 or not.
  - Test automatic rollback (an image that cannot validate).
  - FD: JLC preview checks and 3D models before ordering the first batch.
  - Controller firmware: CAN FD plane link (`link-canfd`) behind
    PlaneLink, with the OTA link-kind guard.

## 2026-11-04 (afternoon): FD board changes done, factory partition dropped, rev C bench

State: master = origin/master (1c9876c), tree clean. Commits today
after a497b0e: aadc3c6 (OV_KILL part named right, lto), 794cd51 /
75cc383 (FD box header, FD termination header, merges c09c53d /
de43d06), d800949 (no `factory` partition), 7290a45 (dispatcher stack),
1c9876c (DHCP restart after AutoIP).

- Rev D is ready to order: fab sets in fab/ of pp-48-core, pp-48-unit,
  controller regenerated and checked (details below). Not ordered.
- FD boards: termination header, controller box header, J2 pin-1 mark
  done (details below). Before an FD order: JLC preview of C492419,
  C34945, 3D models.
- OV_KILL: decided 2026-11-05 without SixUnited's answer (user: at most
  22 V). PM-19V-250W-B R18 84.5k -> 76.8k C26987: 20.83 V nominal,
  19.83-21.87 V worst case (MCP65R46 datasheet tolerances, spec 4.12).
  Board value / LCSC changed in place, no re-route; ERC 0, DRC 0, parity
  clean. Check full-load-release overshoot on the first module (~0.3 V
  margin when every tolerance stacks). Plane boards do not change.
- JLC CPL, 2026-11-05: pcbkit jlcfab wrote bottom-side rotations as
  r + correction; JLC reads them seen from below, 180 - r + correction
  (KiBot mirror_bottom, kicad-jlcpcb-tools and the Fabrication Toolkit
  all do this). Fixed in pcbkit da29f15. The old output had every
  bottom part at KiCad 0 / 180 turned 180 deg (core U1, D1, link / chain
  connectors, unit U207 / U208, optos, Q, D1 / D51, controller-fd J15).
  All six fab/ sets (rev D and FD) regenerated. C492419 (270) and
  C7424755 (0, no EasyEDA footprint) added to the tables. Still to do:
  upload each fab/ set to JLC and look at the bottom side in the
  preview (browser extension was not connected).
- Order fixes, 2026-11-06 (from the JLC previews / stock at order time):
  - controller-fd Y2: YXC C9006 had 0 stock -> JGHC S3225000121060
    C390773 (25 MHz, 12 pF, +/-10 ppm), same pads, rotation 0, load caps
    unchanged (dd998c8).
  - XT30 C431092 / XT60 C98732 CPL centroid offsets set to 0 (were dy
    -5.0 / -3.0, J1 showed 5 mm toward the edge on core-fd); rotations
    refitted on the EasyEDA pads: XT30 180, XT60 270 (e8a7130). Affects
    pp-48-core, pp-48-unit and both FD variants.
  - PM-19V-250W rev A: R12 84.5k -> 76.8k C26987 (OV_KILL ~20.8 V, as
    rev B), JLC rotation table added (LTC7810 LQFP 270, Kemet-E 180).
    Rev B: Q3 SOT-89 dx -0.59. Fab sets regenerated (e611c09).
- Rev C bench board (granite-cb374b, 192.168.64.115 by DHCP, on
  /dev/ttyACM0; admin password: ask the user). Flash backup of its old
  layout: ~/Granite/attic/revc-90649bcb3748-flash-2026-11-04.bin
  (`espflash write-bin 0 <file>` restores it). Tested on it:
  - New partition layout, wired migration from the old one: works,
    settings / cert / recovery token kept.
  - OTA push over HTTPS (`POST /api/v1/firmware/upload`, session cookie
    from `POST /api/v1/session`), probation, confirm via the broker
    (mosquitto here, ~/.local/share/granite-mqtt/mosquitto.conf, on
    192.168.64.99:8883): works, into both
    slots. `POST /api/v1/firmware/rollback`: works (ota_0 -> ota_1).
  - Not tested: automatic rollback of an image that never validates.
- DHCP / AutoIP race (fixed in 1c9876c, platform/net.rs): after a cable
  replug, a lease arrived at 17.1 s just as lwIP started AutoIP, and
  169.254.x replaced it 0.6 s later; DHCP then thought it was bound and
  the lease only came back at ~270 s (most of the 600 s OTA
  probation). The firmware now watches IP events, and when AutoIP
  displaces a lease it restarts the DHCP client (at most once per
  30 s). Normal boots, 8 soft / OTA / rollback reboots and two cable
  replugs: lease in 1-14 s, no false restart. The recovery path itself
  has not fired yet: with the link down lwIP neither counts DHCP tries
  nor starts AutoIP, so a board-side replug cannot set it up; it needs
  the link up and DHCP unanswered for ~15 s (switch or router side).
- Evening, all on master: stacks measured with lto under load (HTTPS x4
  parallel, OTA upload, Modbus, MQTT; console `stacks`, 9a9f837, real
  FreeRTOS task names via platform::spawn). dispatch was 83 % of 24 KB
  (two PlaneClient copies) -> PlaneClient on the heap (8512 -> 464 B),
  now 18 %; sys_evt had 956 B free of 2304 -> 4096, now 2.7 KB free.
  Every task >= 1.2 KB free; dispatch must be re-measured with the real
  plane link (still the stub).
- DHCP / AutoIP race, root cause (432bb2b): lwIP 2.2 neither stops AutoIP
  in dhcp_bind nor stops AutoIP's ACD in autoip_stop, so whichever ACD
  probe finishes last sets the address. ESP-IDF's DISCOVER backoff (0,
  0.5, 1.5, 3.5, 7.5 s, then 4 s) made TRIES=4 start AutoIP 7.5 s after
  link-up, right where this switch's first answered DISCOVER lands.
  Fix: components/granite_lwip (C: acd_remove + autoip_stop on the tcpip
  thread on every routable address) + CONFIG_LWIP_AUTOIP_TRIES=10
  (31.5 s). Bench: 13 boots, lease at 12.8-14.5 s, no 169.254. Upstream
  issue drafted for the user (lwIP savannah + ESP-IDF), not filed; same
  code on lwIP master and esp-lwip 2.2.0-esp.
- Small firmware bugs seen, not fixed: `/api/v1/firmware` lists the
  other slot as `size 0, version ""` even when it holds a valid image;
  the rollback call answers with an empty body.
- Next:
  - First batch is the CAN FD generation (user, 2026-11-04), not rev D.
    Rev D fab sets stay ready; order and bench (clock stretch through
    the ISO1640, 8-plane rise time) only if rev D comes back.
  - Firmware builds one link per image (ADR 0006 component 7):
    `link-canfd` first; `link-i2c` waits for rev D. OTA guard on the
    link kind.
  - SixUnited answer -> R18 or not.
  - Test automatic rollback (an image that cannot validate).
  - FD: JLC preview checks and 3D models before ordering.

## 2026-11-04: rev D safeguard, CAN FD generation started (ADR 0006)

Morning state (see the afternoon section for now). Two lines of
boards now live side by side:

- **Rev D (cabled, isolated I2C)**: power/pp-48-core, pp-48-unit,
  controller/. Buildable. Changes today:
  - Core ISO1640 U4 turned round (9fd8541): side 1 (single node, 80 pF,
    static output offset) on the plane MCU, side 2 (shareable, 400 pF)
    on the cable. Before, up to 8 planes' side 1 shared the cable bus,
    which TI rules out. DRC / ERC clean, R26 / R27 are the side 1
    pull-ups. Rev D doc: capacitance budget for both link connectors
    together (one bus): 10 pF + 15 pF per plane + ~50 pF/m <= 350 pF.
  - Controller D4 LED -> KT-0603G C12624 (old part had 2 in stock).
    Stock check of all 128 parts on core / unit / controller: fine for
    5 / 20 / 5 boards.
  - Docs synced with the boards (a0c87f8): ADR 0005 sizes (core 56.1 x
    72.1, unit 78.6 x 72.1), LM5069-2 + firmware latch, no chain cable
    wording left.
- **CAN FD generation (no cables at all)**: docs/adr/0006-plane-link-can-fd.md
  (hardware) and firmware/docs/adr/0005-plane-link-can-fd-transport.md
  (transport), both Accepted (see below).
  - One row on the bar: controller, core 1, its units, core 2, ... The
    link (CANH, CANL, LINK_GND, AUX_12V) runs through every board on a
    2x3 A2541 joint beside the 2x7 chain joint, pin 1 at top + 30.0 mm
    on every board. ISO1044 per core, MCP2518FD on the G070 (G0B1
    FDCAN1 on the same PB8 / PB9 as a drop-in build), controller
    MCP2518FD on the W5500 SPI + TCAN1044V. AUX_12V OR'ed from every
    core feeds the controller. Right-end termination: two jumper
    caps on a 2x2 header on the last board.
  - Projects: power/pp-48-fd/tools (copied generator), power/pp-48-core-fd
    (68.0 x 72.0 mm: 12 mm wider for the link domain's >= 2 mm
    isolation channels), power/pp-48-unit-fd (78.6 x 72.1),
    controller-fd/ (105 x 50). Schematics ERC 0; boards DRC 0
    unconnected / parity clean (unit: rev D's 6 pth_inside_courtyard);
    every part in JLC stock. Rebuild: pp-48-fd/tools/fd_layout.sh,
    controller-fd/tools/fd_build.sh (KRT steps not bit-exact).
  - Before ordering any FD board: 3D models of the new parts, JLC
    placement preview of the bottom-side 2x3 / 2x7 rotations, the open
    review asks of ADR 0006.
- **Firmware** (all on master, `cargo test --workspace` 479 pass, clippy
  clean):
  - granite-proto::can: ids, segmenter, reassembler (7c39a71).
  - mcp2518fd: facade over the mcp251xfd crate (0af8d56). INT0 / INT1:
    inputs on the plane (pulled up), outputs low on the controller
    (open there). mcp251xfd pulls RUSTSEC-2024-0370 at build time only.
  - plane-fw (8d898e6): STM32G070 binary, embassy 0.6, rev D I2C1 slave
    link, bus / status tasks, 46.3 KB flash of a ~56 KB slot. DFU and
    MCU temperature are stubs; nothing run on hardware. One mutex
    around Plane: a request mid-poll can stretch SCL ~25 ms at four
    units (bench-measure).
  - granite-core / sim (7319d12): PlaneLink::event_nodes (was
    int_asserted), SYNC sender, sim CAN transport with frame loss
    (`granite-sim serve --link can --drop-every 12`).
  - The controller's real plane link (I2C or CAN) is still the stub,
    on purpose, until a board can be measured.
  - ESP32-C6 flash: image 1.85 MB = 70.7 % of a 2.5 MB OTA slot (~750
    KB free, grew ~89 KB in two weeks). Levers: lto = true (not set),
    drop the factory partition (~3.9 MB slots, needs a wired reflash:
    decide before boards ship). Both done on 2026-11-04: see below,
    1,654,816 B = 41.39 % of a 0x3D0000 slot.
- Housekeeping: the second clone ~/Granite/Electronics/granite_controller
  moved to ~/Granite/attic/granite_controller-2026-11-04 (its recovery
  tokens copied to firmware/, gitignored). Work only in this checkout.
  .claude/worktrees/ is gitignored. GPG pinentry and the SSH key unlock
  time out now and then: retry.
- Open questions walked with the user (972ef5c, 918f21c). ADR 0006
  and firmware ADR 0005 are Accepted:
  - FD: G070 + MCP2518FD now, G0B1 drop-in later; bus-off auto
    recovery, counted; EVENT stays a bare flag.
  - FD right-end termination: jumper caps on a 2x2 pin header per
    board (was two solder jumpers), both caps on the last board.
  - FD controller sits anywhere: keyed 2x3 box header (right-angle
    C34945 fitted as J15; C9136 / C9141 were 2x6 parts) and a
    pre-made 6-pin 2x3 IDC ribbon (AVR-ISP
    type, <= ~1 m) onto core 1's bare link plug (was the right-angle
    socket J15 on the bar).
  - Every future plane type provides the isolated 12 V aux; the core
    keeps the TCA9548A.
  - The node has no DC-ATX converter: the slot's 19 V goes into the
    Halo Gorgon board's own DC input (R1). The 2026-10-28 wording was
    wrong and is fixed everywhere.
- Next, board changes the answers need (FD only, DRC + stock again):
  - Done: core-fd / unit-fd termination is now one 2x2 2.54 mm header
    each (JP1 / JP301, C492419 XFCN PZ254V-12-4P, extended, ~59.7k in
    stock): 1 CANH / 2 TERM_H, 3 CANL / 4 TERM_L, caps on 1-2 and 3-4.
    Caps: C5305 (2.54 mm open-top, ~911k in stock), not assembled,
    two per row (last board). core-fd's link plug J2 has a pin-1 silk
    mark (F and B). Scripts: pp-48-fd/tools/fd/core_term.py,
    unit_term.py (fd_layout.sh header). ERC 0; DRC 0 errors / 0
    unconnected / parity clean (unit: rev D's 6 pth_inside_courtyard);
    core isocheck 2.0: 0 pairs. Add C492419 to the JLC rotation check.
  - Done: controller-fd J15 is a keyed 2x3 right-angle box header
    (C34945 BOOMELE, ~2.7k in stock; C9136 / C9141 were 2x6 parts) on
    B, same pad grid, face 4.8 mm past the edge, pin 1 at the bottom of
    the column. Straight IDC ribbon = pin n to pin n (link.py pinout).
    ERC 0, DRC 0 errors / 0 unconnected / parity clean. JLC rotation
    90 in pcbkit.toml. Core 1's plug is not keyed: fit by the pin-1
    mark.
- Next, checks still open (ADR checklists):
  - OV_KILL 22.7 V vs the Halo Gorgon board's maximum DC input (not
    known: asked SixUnited 2026-11-04; if < ~24 V, R18 on PM-19V-250W-B
    84.5k -> 76.8k, see ADR 0003. U2 MCP65R46 sets it, not the TPS3701).
  - DG128 drawing and second source; node connector soak test; unit
    hot-swap power limit / timer vs two slot insertions; where the slot
    output voltage is read (ADR 0001).
- Rev D fab sets regenerated 2026-11-04 (pcbkit jlcfab, fab/ of
  pp-48-core, pp-48-unit, controller): DRC 0 errors / 0 unconnected /
  parity clean, ERC 0, LCSC on every placed line, CPL = BOM. In JLC's
  preview check core Y1 (no rotation correction). J5 SWD hand-fit.
- Firmware flash: granite-fw release has lto = true (1.65 MB) and, as
  of 2026-11-04, no `factory` partition - **decided and done**. Two
  0x3D0000 (3,997,696 B) OTA slots at 0x50000 and 0x420000, 64 K free
  at the top of the 8 MB. `espflash save-image` reports 1,654,816 /
  3,997,696 B = 41.39 %; at ~89 KB / 2 weeks the slot fills around
  2027-10 instead of 2027-04. Reasoning recorded in firmware ADR 0001
  decision 11: rollback means an update never overwrites the running
  slot, so one slot always holds the last image that self-validated and
  two bad updates in a row cannot brick the board; `factory` only
  covered both OTA images being invalid at once, and it never helped
  with an image that validates but is subtly broken. Cost: both slots
  invalid = USB. Bench boards move to the new layout with the ordinary
  wired flash (`--target-app-partition ota_0 --erase-parts otadata`);
  `nvs` keeps its offset, so settings, cert and recovery token survive.
  Bench-checked 2026-11-04 on a rev C board (granite-cb374b, old layout
  with OTA history, flash backup in ~/Granite/attic/): boots ota_0 on
  the new table, same cert, link + DHCP + HTTPS up. The first LTO image
  boot-looped: stack protection fault in the 12 KB "dispatch" thread
  (PlaneClient 8.5 KB, inlined constructor = two copies in one frame);
  DISPATCH_STACK = 24 KB fixed it (main.rs). Other threads' stack
  margins with LTO not measured yet. OTA on the new layout: see the
  afternoon section above.

## 2026-11-02: plane chain without cables (ADR 0005 decisions 4, 7)

- The boards plug into each other on a mounting bar: unit J301 = CJT
  A2541WR-2x7P right-angle plug (C5136987, 87 in stock), body flush with
  the left edge; core J301 / unit J302 = A2541HWR-2x7P right-angle socket
  (C19100281, 430), face 4 mm past the right edge. Gap 4..6 mm. One
  pinout for both (plug pin n = socket pin n, chain.py), pins v
  42.5..57.74, pin 1 at the top. KiCad stock footprints
  (PinHeader / PinSocket_2x07_P2.54mm_Horizontal) match the CJT drawings.
- Swapped on the routed boards (not rebuilt): router copper on the chain
  nets dropped, relink, core: krt-reroute --keep; unit: route_unit.py
  (band heads for two columns, +3V3 trunk J301.13 -> J302.13, strip
  pours off the socket's columns), route_unit.sh RESUME=1 HOLD=+3V3
  with the chain nets and /Input/GATE, one mazefix +3V3 hop on In1 in
  the strip, dangling stubs removed one by one under DRC (pcbkit prune
  cut a live +3V3 link here). With KRT rip-up off the strip did not
  route (3 open).
- tools/boardfit.py link() places the pair for a rebuild; place_core.py /
  place_unit.py use it. The chain footprints' silk lines are removed on
  the boards (they hang past the edge): one lib_footprint_mismatch each.
- DRC: core 0 unconnected, parity clean, 3 silk_edge (as before) + 1
  lib mismatch; unit 0 unconnected, parity clean, 6 pth_inside_courtyard
  + 3 silk_edge (as before) + 2 lib mismatch. ERC 0 both. jlcfab
  corrections: plug 90, socket 270 (fitted on the body side).
- Manual (site/) and ADR 0005 updated; check the first frame's bar with
  the boards screwed down and the joints unplugged (ADR 0005 risks).

## 2026-10-30: repo merge, manual, 3D models, LCSC / stock pass

- granite_controller and granite-plane merged (this repo, pushed to
  delandtj/granite_controller, rename pending): rev C in controller-rev-c/
  (tag rev-c-demo), superseded boards in attic/, manual (site/) rewritten
  for rev D and the planes.
- 3D models: unit J1 / J51 (Degson), J3 / J53 aux sockets, J201 XT60, U5,
  photoMOS / opto; module J2 header; carrier F1. EasyEDA STEPs are not on
  the footprint origin: placement = pad fit + STEP-to-WRL shift.
- Unit: every part has an LCSC code now. INA238 (0 at JLC) -> INA237AIDGSR
  C2864837 on U2 / U52 / U208: pin- and register-compatible for what
  plane-logic/src/drivers/ina238.rs uses (SHUNT_CAL 819.2e6, LSBs,
  DIETEMP, MANUFACTURER_ID probe); gain error 0.3 % (was 0.1 %), offset
  50 uV max (~15 mA on 3.5 mOhm).
- Module: U2 / U3 MCP65R46-1.21 (0 stock) -> MCP65R46T-2402E/CHY C623510
  (2.4 V reference, same hysteresis / open drain / pinout), dividers R12
  178k -> 84.5k (OV_KILL 22.68 V, was 22.75) and R14 133k -> 61.9k (PGOOD
  17.26 V, was 17.30); C13 2.2n 100 V -> GCM155R72A222KA01D C2980802.
  TLV3011A rejected: no hysteresis (PGOOD chatter on the ramp could trip
  the unit's armed PGOOD-loss latch).
- Unit U207 LM5069MM-1 (1 at JLC) -> LM5069MM-2 C111822 (user
  2026-10-30): auto-retry, the latch moves into the core firmware (ADR
  0005 decision 3: U_PGD falls with the input in range -> hold U_OFF
  until unit_reset). Firmware side: plane-logic, after the bug-fix
  branch fw-fixes lands.

## 2026-10-29: firmware specs written (all review asks answered)

firmware/docs/adr, Proposed, every review ask answered by the user:
- 0002 plane core firmware: embassy on the STM32G070, host-testable
  plane-logic crate, A/B bootloader updated over the link (controller
  verifies the signature, plane CRC-32, controller confirms), start-up
  rule (release presses first, OFF slots go back OFF after any reset or
  unit glitch, from backup registers / RAM; core power loss -> STATUS
  "intended state lost" -> controller re-applies), chain discovery and
  2 s re-scan, 20 Hz poll, plane-side sequencing, latches by command
  only, no boot stagger. Press deadline: PC6 toggled by software only.
- 0003 link protocol / granite-proto crate: CRC-8 over address +
  request, block ids, full tag table, command seq with results in
  STATUS, events kept until EV_ACK, SUMMARY block for the 1 Hz poll.
- 0004 controller rev D node model: node id = 8 x (plane addr - 0x30)
  + slot + 1, power / host state axes, rev C verbs kept (force_off =
  hold 5 s then rail cut if the LED stays on; off escalates to it),
  PlaneLink HAL + plane client in granite-core, Modbus map v2, plane
  updates manual by default, rev D hardware assumptions (plane link on
  HP I2C, dry inputs on GPIOs, two 12 V inputs OR-ed).
Done since: docs/controller-rev-d.md (rev D board as a delta to rev
C); granite-proto (d08bcc0, 83 tests); plane-logic (5ad42b8, 9c6f2b6,
106 tests, Plane = 2.6 KB RAM, thumbv6m clean); PlaneLink trait in
granite-core hal.rs (dcb9b9a); fake plane link in granite-sim
(e781f98: planes from plane-logic's sim devices, scenario [[plane]],
fault knobs, scenarios/two-planes.toml, tests/plane_link.rs = a hand
client that is the seed of the real one). Workspace 373 tests green.
NEXT (firmware): the controller plane client in granite-core (ADR 0004
decision 5) against the fake plane, then the node model swap (rev C
paths out, msg / Observed / rules / Modbus v2 / API). Hardware for the
link spike: NUCLEO-G070RB (to order) + the C6 devboard; then plane-fw
and plane-boot (embassy) on the Nucleo.

## 2026-10-29 (late): plane boards - press deadline drawn, unit routing in progress

Schematics (ERC 0 both): chain now JST PH 14 (S14B-PH-K-S C157938, 381 in
stock), IN 1 3V3 ... 12 P3_SCL, 13 PRESS_EN, 14 EXP_RSTN, OUT = IN read
backwards (cable pin n -> 15 - n), pins v 35..61 on every board (ADR 0005
decision 4). Press deadline (docs/press-deadline-line.md, decided): unit
Q10 2N7002 + R31 on the photoMOS LED returns (PRESS_RTN), core U301
74LVC1G123 (pp:74LVC1G123, a single-unit copy: tools/sch places unit 1
only) + R301 / C301 ~1 s, R302 / R303, MCU PC6 PRESS_TRIG, PC7 EXP_RSTN.
LCSC codes rechecked on JLCPCB's own API (see the next section's note):
only LM5069MM-1 (1 in stock) is open.

Boards rebuilt from the netlists (mkboard -> outline -> place_*.py ->
setrules). Unit now 78.5 x 72 (strip 19.5 mm: two FETs side by side
under J302 plus hole H4). Strip power path re-placed top-down (XT60 ->
C201 -> D201 -> shunts R201 / R202 stacked -> USENSE column -> Q202 / Q203
tabs up -> VBUS along the bottom and up the column right of J302, via
field). Core: ROUTED 2026-10-30 (tools/route_core.sh <placed board>, in
power/pp-48-core): DRC 0 unconnected, parity clean, only the 2 PTH-in-courtyard
items of L2's pocket vias plus silk; tools/isocheck.py: no controller-island
copper within 1 mm of the bus world on any layer. route_core.py draws the
island / pocket / EXT pours, the bands and the Fly-Buck SW track; VIN is
krt-route's In2 plane. Core MCU pins reassigned for the fewest crossings
(sch/blocks/mcu.py CORE_PINS; ratsnest crossings 38 -> 13); the firmware's
copy is firmware/plane-core-pins.toml, written by gensch.py core (ADR 0002
table updated; plane-logic comments still say PC6 / PC7). NEXT: silk,
connlabels, jlcfab for both boards; user review.
Core address straps (2026-10-30): the solder jumpers JP1-3 became a
3-way SMD DIP switch SW1 (KingTek DSHP03TSGET, C50844, 1.27 mm pitch) on F
right of U3, ON = 0, address 0x30 + ADR[2:0]; swapped on the routed board
(ADR0-2, +3V3, SWDIO rerouted with krt-reroute --keep, one mazefix GND
hop), place_core.py (core.py table) has it for a rebuild. Firmware ADR
0002's pin table still says "closed = 0": same polarity, the switch's ON.
SWD (2026-10-30): J6 ARM Cortex 10-pin header (Samtec FTSH-105-01-L-DV-K,
C5155080, keyed shroud; KiCad PinHeader_2x05_P1.27mm_Vertical_SMD) on F
right of U3 below SW1, for stock probe ribbons; the Tag-Connect pads J5
stay (no part). J6 drawn as Conn_02x05 (the ARM SWD symbols are
probe-side outputs: two on one net fail ERC).

Unit routing (tools/route_unit.sh <placed board>, in power/pp-48-unit):
route_unit.py hand copper (rev1 slot copper via route_hand.column, In2
band of 10 rows: EXP_RSTN / PRESS_EN / CH3..CH1 to a ladder in the strip,
SEG_SCL / SDA to taps in slot A; EXP_RSTN row to a tap by U5; +3V3 trunk
J301.1 -> J302.14 with slot taps; strip pours, Kelvin, gate escapes; GND
pours) -> unitsplit.py (band nets cut by region for KRT) -> krt-route ->
join -> redraw -> up to 3 krt-reroute --keep passes. State: DRC 0 errors,
~10 unconnected, all at expander U5 (pins 28 EXP_RSTN, 29 SEG_SCL, 12
U_OFF, 24 U_PGD) and +3V3 across the slot B / strip edge: U5's top pins
are boxed in by its supply escapes. NEXT: escape U5's top / right pins by
script (like its supply pins) or move U5 / its caps toward the strip, then
re-run; then the core (route_hand.py core() minus the tile, band rows to
J301), gndstitch, silk, jlcfab. tools/pmmount.py was missing from the
split: copied to power/tools/.

Re-run from scratch (unit; the core the same with place_core.py, no
route script yet), in power/pp-48-unit with W a scratch dir outside the
project and PCBKIT_CONFIG=$PWD/pcbkit.toml:

    python3 ../pp-48/tools/gensch.py unit
    kicad-cli sch export netlist --format kicadxml -o $W/net.xml pp-48-unit.kicad_sch
    pcbkit mkboard $W/net.xml . $W/mk.kicad_pcb
    pcbkit outline $W/mk.kicad_pcb $W/ol.kicad_pcb
    python3 ../pp-48/tools/place_unit.py $W/ol.kicad_pcb $W/pl.kicad_pcb
    ../pp-48/tools/route_unit.sh $W/pl.kicad_pcb      # writes pp-48-unit.kicad_pcb
    kicad-cli pcb drc --refill-zones --schematic-parity --severity-all pp-48-unit.kicad_pcb

(pcbkit = ~/Electronics/pcbkit/bin/pcbkit; DRC in a copy next to the
.kicad_pro, tools that save through pcbnew rewrite the .kicad_pro beside
their output.) Where the unit's U5 opens are: route_hand.py expander()
draws U5's supply escapes (pins 27 / 31 out to pad vias); its top pins
28 EXP_RSTN / 29 SCL / 30 SDA and right pins 12 U_OFF / 24 U_PGD need the
same treatment or more room (U5 sits in slot B at EX, EY of route_hand.py
and place.py UNIT_B; the strip's B side starts at x 150). Open item kept
from before: LM5069MM-1 C486026 has 1 in stock (LM5069MM-2 C111822 7k
would need a firmware latch through U_OFF): user decision.

## 2026-10-29: repo split from granite_controller

This repo was split out of granite_controller (filter-repo, history
kept): power/pp-48, pp-48-core, pp-48-unit, firmware/, the plane ADRs
and docs. granite_controller keeps rev C (board + firmware) for demos;
the plane copies there are stale from the split on and get removed once
no session works on them there.

Decided by the user (2026-10-29), see README.md "Direction": own A/B
bootloader on the plane core, flashed from the controller over the
link; plane core owns sequencing; several planes per controller on
isolated I2C (ADR 0005's "RS-485 link" wording is wrong, link.py is
ISO1640 I2C); rev D hardware lands here too.

NEXT:
- Firmware ADRs as component specs: plane-core firmware (I2C slave,
  chain scan per mux channel with re-scan on NAK, per unit TCA6424A /
  INA238 x3 / ID ADCs / U_OFF / U_PGD, sequencing, EVENTS + EXP_INT,
  bootloader and update over TLV), the shared TLV protocol crate (ADR
  0001 tag table plus a UNIT block and topology in INFO), controller
  rev D node model (Plane trait replacing NodeSwitches / NodeSense,
  nodes = (plane, slot), Modbus map v2).
- Then the workspace: granite-proto, plane-fw + plane-boot (thumbv6m),
  granite-fw's hw layer for rev D, a fake plane in granite-sim.
- Rev D board: new KiCad project here (from rev C minus the node
  section, 12 V input matching the plane's J4).


## (history from granite_controller below)

Handoff - granite controller (updated 2026-10-29)

Read this first, then docs/controller.md and docs/power-board.md.

## 2026-10-29 (later): chained plane STARTED - both projects drawn and placed

ADR 0005 Accepted, ADR 0004 marked partly superseded. Two projects:
power/pp-48-core and power/pp-48-unit (own .kicad_pro / sch / pcb,
pcbkit.toml); tools, pp.kicad_sym and pp48.pretty stay in power/pp-48 and
are shared (lib tables point at ../pp-48). Schematic: `tools/gensch.py
core|unit` (blocks cinput.py, uinput.py, chain.py new; mcu.py
block(tile=False); unit.py expander P13 U_OFF / P27 U_PGD are ports).
ERC 0 on both. Unit refs: slots as drawn (slot B +50), input 2xx, chain
J301 IN / J302 OUT; core keeps rev1 refs, chain J301.
- Chain pinout (chain.py, ADR 0005 decision 4): IN 1 3V3, 2/3 P0, 4 GND,
  5/6 P1, 7 GND, 8/9 P2, 10 GND, 11/12 P3; OUT = IN read backwards; flat
  cable pin n -> 13 - n. All headers on B (F is under the modules), THT
  S12B-PH-K-S C157943 (40 in stock; SMD S12B-PH-SM4-TB C378994 had 7).
  On B the IN pin 1 and the OUT pin 12 (3V3, then P0) are at the bottom,
  pins at v 39..61 on every board, so the cables run flat.
- Unit board 76 x 72 (user 2026-10-29: 9 mm left margin for the IN header
  and the left holes, instead of squeezing it into slot A): margin x 91-100,
  slots at x 100 / 125 as rev1, strip x 150-167 (17 mm: XT60 courtyard is
  16.55). tools/place_unit.py: rev1 slot table + strip (XT60 top, H3 below,
  C201, D201, shunts, Q202 / Q203 on F; U207 / U208 / dividers on B; J302
  on B at the right edge; H4 bottom right). Unit hot-swap: 2 x 6 mOhm =
  3 mOhm (18.3 A), PWR 20.0k (~75 W), INA238 0x44.
- Core board 56 x 72: rev1 core (tools/core.py table, x 52-100) minus the
  tile parts plus an 8 mm right margin (J301 on B, H3 / H4); mux U6 moved
  by the header (rot 180, channel 0 lowest = P0), XT30 J1 at the bottom
  edge. tools/place_core.py. The former tile area (bottom right) is mostly
  empty now: the core could shrink if the user wants.
- tools/boardfit.py: put / fit (by courtyard) / chain (header orientation
  search) shared by both placement scripts.
- Board flow (per project dir, scratch for out files): gensch ->
  netlist -> pcbkit mkboard -> outline -> setrules -> place_unit.py /
  place_core.py -> copy the .kicad_pcb in -> setrules on the project.
  Placement DRC: 0 errors besides unconnected (unit 371, core 170),
  parity clean. NOT ROUTED, not reviewed by the user.
- LCSC, checked on JLCPCB's own parts API 2026-10-29 (jlcsearch's mirror
  is stale and misses many parts; query
  jlcpcb.com/api/overseas-pcb-order/v1/shoppingCart/smtGood/selectSmtComponentList
  with {"keyword": ..., "presaleType": "stock"} instead): TCA9548APWR
  C130026 24.8k, BSC040N10NS5 C534334 36k, HoJLR 7 mOhm C2904232 3.9k,
  XT60 14k, XT30 47k, TCA6424A 18k, LM5069MM-2 C111822 7k. New codes put
  in: SMDJ60A C2990209 (1.6k; 5 kW 5.0SMDJ60A C522704 15k fits the same
  SMC pads), 47 u 100 V 10 x 10 RVT2A470M1010 C87862 (14k), 6 mOhm 2512 3 W
  SMA25A3FR006T C2692028 (7.6k). OPEN: LM5069MM-1 C486026 has 1 in stock
  (no other code); PH 12 THT C157943 has 40, the SMD S12B-PH-SM4-TB C378994
  now 1578.
NEXT: user review of both placements and the LM5069-1 / PH header
choices; then routing per board (unit: reuse
route_hand.py slot copper / In2 bus / channel with origin at x = 100 and
the channel starting at J301 instead of a column edge; strip power copper
new; core: route_hand.py core() minus the tile copper, channel rows to
J301). The boards' LCSC fields predate the new codes: update the
footprints from the schematic before jlcfab.

## 2026-10-29: NEXT = chained plane (ADR 0005, Proposed, all asks decided)

The single-board PP-48 is frozen at tag pp48-rev1 (b607eca: N = 2,
core + 1 unit, routed, DRC clean, never reviewed by the user). The user
wants it different: docs/adr/0005-chained-plane-boards.md. Summary:
- Two board designs: a CORE board (MCU, mux, link + isolators, isolated
  12 V module, 3V3 buck, own XT30 48 V input with TVS, no fuse) and an
  identical UNIT board (~66 x 72 mm: the rev1 unit - two 25 mm slots,
  TCA6424A in slot B, In2 bus - plus a ~16 mm input strip on the FAR
  side, right of slot B).
- Unit input strip: XT60PW-M at the top edge, SMDJ60A, input caps,
  LM5069-1 LATCH-OFF hot-swap (~3 mOhm, ~18 A; 1-2 BSC040N10NS5, SOA to
  check incl. riding through both slots' insertion), INA238 0x44 on the
  unit segment, U_OFF on expander P13 / U_PGD on P27 (the two spares),
  two M3 holes; In2 VBUS plane per board.
- Chain: JST PH 2.0 12-pin side entry at the unit's left edge and in the
  strip at the right edge, core at its right edge; straight 1:1 cable.
  Pins: P0..P3 SDA/SCL, 3V3 (from the core, units have no buck), GND x 3.
  The rotating channel goes through each board: left P0 = own segment,
  left P1..P3 -> right P0..P2, right P3 n.c.; core Pk = mux channel k.
  Max 4 units = 8 slots. No VBUS in the chain.
- First steps: LCSC checks (PH 12-pin side entry + clone, XT60PW-M,
  XT30PW-M, 6 mOhm 2512, LM5069-1), then the project split (default: two
  KiCad projects power/pp-48-core and power/pp-48-unit sharing the
  tools; ADR open question), unit schematic (unit.py + chain ports +
  input block from input.py scaled), core schematic (input.py shrinks to
  the XT30 input, mux channels 0-3 to the chain connector), then
  placement / routing per board. Mark ADR 0004 decisions 3, 4, 5, 7, 8
  superseded and set ADR 0005 Accepted when implementation starts.
- Reusable from rev1: tools/sch (unit.py, TCA6424A symbol in
  pp.kicad_sym), route_hand.py's slot copper, In2 bus, Col.pad_via,
  keep-outs (bus no-via band, SENSE pour areas), U3 / U10 escapes;
  netsplit (per-unit split is moot with one unit per board; the slot A
  expander split at the bus still applies); copycol is not needed.
- KRT gotchas learned in rev1 are in the memory file
  tool-gotchas-mcp-krt (pads only, In2 blindness, pours).

## 2026-10-28: plane redesign direction (ADR 0004, Proposed)

Open, controller revisit (user 2026-10-28, not started): the plane now
does per-node power, PWR_SW / RST_SW (photoMOS) and power-LED sense, so
the controller's relay / front-panel section for 8 nodes duplicates it;
the controller is also built for a 19 V input: adapt it to the plane's
isolated 12 V aux (ADR 0003 decision 14, kept). Revisit what the
controller keeps (ESP32, Ethernet, probes, link master to the planes).

Isolated 12 V aux (revised 2026-10-30, ADR 0003 decision 14): Fly-Buck
LM5018 C471040 + Coilcraft LPD5030V-333 C5441621 (1:1, 33 uH, 1000 V
winding to winding, 4.8 x 4.8 mm), ~1.2 W. The SRF0703 was dropped: its
real land pattern (LCSC footprint, datasheet 0.4 mm gap) puts the two
windings' pads 0.46 mm apart and it has no isolation rating. The
LPD5030V has one winding per side, so the island barrier is straight
(1.48 mm between the pad columns under the part); no pocket, no vias.
L2 sits on the island strip's right edge (u 31-33 band), rot 180. JLC
holds ~23 LPD5030V: fine for prototypes. Controller revisit: add ~100 uF
on its 12 V input for the radio's TX peaks (the aux is no longer sized
to carry them alone). J4 (JST PH 2, pin 1 CTRL_12V, pin 2 CTRL_GND) is
the controller's 12 V input: match it in the controller revisit.
3D models: J1 / L2 from LCSC (pp48.3dshapes, offsets checked in renders).

Board ROUTED as 2-slot UNITS (2026-10-29, ADR 0004 decision 9; N = 2 =
core + 1 unit + end strip, 106 x 72 mm): DRC 0 unconnected, 0 parity, 0
errors, 3 silk warnings (core D1, as before). Not yet reviewed by the
user. Schematic: sheets/unit.kicad_sch (blocks/unit.py) instantiated N/2
times, refs +100 per unit, slot B +50, nets /Unit u/A_* and B_*; root
nets UNITu_SDA / SCL, mux channel k = unit k+1. TCA6424A U5 (pp symbol,
VQFN-32 EP3.15) with C9 / C13 / R30 placed in slot B; segment pull-ups in
slot A; slot B straps INA238 0x41 / ADC 0x52. Board:
- place.py: slot table for both slots, unit parts UNIT_A / UNIT_B;
  photoMOS stack 0.6 mm lower (clear of the bus ladder).
- route_hand.py: slot copper in every slot; per unit the In2 channel (4
  pair positions), +3V3 trunk and the In2 BUS of slot A's expander lines
  (via ladders at slot A's old expander spot and beside U5 in slot B);
  bus ends and the expander supply escapes are one-pad board-only
  footprints (Col.pad_via, refs BV / PV) because KRT only routes to pads;
  In2 no-via rule area over the bus ("bus u", KRT places vias without
  looking at In2), F rule areas over the SENSE pours ("pour c", KRT runs
  signals through other nets' pours); U10 PGD escape via like U3; J3 GND
  pins 5-6 joined; 4 GND vias in U5's exposed pad. Fences "unit-edge" at
  every unit edge incl. last unit / end strip.
- netsplit.py: +3V3 / UNIT* per unit, and slot A's expander nets
  /Unit u/A_* split at the bus (<net>_SB in slot B).
- copycol.py: unit pitch 50, /Unit 1/ -> /Unit u/ (N = 4/6/8 copy path
  not exercised yet: N = 2 has one unit).
The run needed krt-reroute passes on the split board for a few nets
(UNIT1_SCL, A_PGD_SB, A_OVK, B_PG, A_LQ) and pcbkit prune for 3 unused
escape vias and the core VIN stub. Core channel now serves N up to 8.

Earlier (per-column board, superseded above; the core details still hold):
Board ROUTED with the core (2026-10-29, N = 2, 106 x 72 mm): DRC 0
unconnected, 0 parity, 0 errors; 3 silk warnings (TVS D1 outline under
the XT90 pads, clipped by the fab); the 5 old exclusions are gone. Flow
(pcbkit.toml header): mkboard -> outline -> setrules -> place.py ->
core.py -> route_hand.py -> netsplit.py split -> krt-route -> netsplit.py
join -> route_hand.py -> copycol.py -> gndstitch.py -> pcbkit silk. KRT
does not count In2 tracks as connections, so +3V3 and the COLn_SDA / SCL
nets are renamed per column for the router (tools/netsplit.py) and joined
back after; without that it tries to join core and columns on F / B and
leaves the columns open. Core copper (route_hand.py core()): XT90 VIN ->
TVS / C2 / shunts as wide B tracks, C1 by an F track; TSENSE pour shunts
-> FET tabs; VBUS pour under the FET sources with 30 vias to In2; Kelvin
U7 SENSE (over F) / VIN and U8 IN- / IN+ to the shunt pads. In2 channel
rows dip at the core edge UNDER that via field (so the tile VBUS feeds the
In2 plane above the rows, which reaches the columns), run left along the
bottom to a via ladder, F tracks up to the mux pins; +3V3 trunk ends on a
via at the core edge, F track to L1. Isolation: CTRL_GND pours F / In1 / B
over the controller world, 2 mm rule-area band around it (no copper on any
layer), no In2 under it. Placement changes from the reviewed draft: U7 and
its parts left of the shunts (the room right of Q3 is VBUS vias), mux U6
and C1 rot 180, C14 / C15 on F by C1, shunts 0.45 mm up (courtyards), R11
under Q3's gate pin. J1's retention pegs (MP) now on GND (were one NC net
that DRC wanted joined). LIMIT: the core channel handles N <= 4 (mux
channels 0-3 face the ladder); N = 6 / 8 needs channels 4-7 from the far
side of U6, route_hand.py stops with a message. Not reviewed by the user
yet: core routing, KRT's F runs under the XT90 body.

FIXED 2026-10-29: the slot clamp D1 (SMBJ60A) and bus TVS D1 (SMDJ60A)
were drawn with Device:D_TVS (bidirectional symbol) and pad 1 (= cathode
on D_SMB / D_SMC) on GND: a unidirectional part would conduct forward
across the rail. Now Device:D_Zener, pad 1 on OUT / VIN. The same bug is
in power/pp-48-2s (slot.py D1, input.py D1): not fixed there (superseded
project), fix before building one. Input sheet resistors renumbered
R33-R38 (R3-R8 collided with the 3V3 buck).

Input sheet DRAWN (2026-10-29, tools/sch/blocks/input.py): J1 XT90PW-M
-> D1 SMDJ60A + C1 47u / C2 2.2u -> R1 || R2 2 x 4 mOhm 2512 -> Q2 || Q3
BSC040N10NS5 (10 Ohm gate resistors each) -> VBUS; U7 LM5069MM-1
(latch-off; UVLO 143k / 10k, OVLO 124k / 4.99k, PWR 10.2k ~75 W,
TIMER 220n), Q4 TILE_OFF on UVLO (R14 pull-down = tile on), PGD pull-up
-> TILE_PGD; U8 INA238 0x40 on I2C2 (IN+ VIN, IN- TSENSE, VBUS pin = tile
out, ALERT -> TILE_AL with pull-up); VIN_SNS 220k / 10k + 100n. ERC 0.
Sheet order now Input, Supplies, MCU, Mux, Link. LCSC still to check
for this sheet: XT90PW-M (no code), SMDJ60A (no code), 4 mOhm 2W 2512
(no code; fallback 4 x 7 mOhm C2904232 = 1.75 mOhm, limit 27.7-35.1 A),
LM5069MM-1 C486026 (stock), BSC040N10NS5 C534334, C1 47u 100V
electrolytic (no code). Aluminium electrolytics in the immersion fluid
are fine (user 2026-10-29). Board not regenerated with the core yet.

Core sheets STARTED (2026-10-28): power/pp-48/tools/sch/blocks mcu.py
(PP-48-2S MCU cut down: I2C1 slave link, I2C2 master to mux + front end,
TILE_OFF / TILE_PGD / TILE_AL / MUX_RST, TILE2_* for the end cap at
N = 6/8, VIN_SNS), mux.py (TCA9548A 0x70, channel k = column k+1, reset
FET), link.py (PP-48-2S as is), supplies.py (LM5164 3V3 from VIN, ahead
of the tile hot-swap; isolated 12 V module U2, 2026-10-29). ERC: only VIN_SNS / TILE_* open (input sheet not
drawn). Board not regenerated yet (no core parts on it). Decided (user):
input connector Amass XT90; isolated 12 V aux = own converter (~5 W;
controller measured 0.037 A at 19 V without I2C / extensions). Open,
LCSC stock not verifiable from here: LM5069MM-1 C486026 (maybe 0 stock;
LM5069MM-2 C111822 in the columns too), XT90PW-M (no code found; XT90
(2+2) C3040692 seen), BSC040N10NS5 C534334, shunt 3 mOhm 2512 C349183,
TVS SMDJ58A C782875, LM5161 C468246 (Fly-Buck, 100 V), coupled inductor
with >= 1.5 kV isolation (Wurth 750342178 / 750315039, Coilcraft
ZA9672-BED: no LCSC code found), TCA9548APWR C130026 (unverified).

User: plane gets a full overhaul, modules vertical, N = 2/4/6/8, height
as low as possible, every column copy-paste identical. Written down in
docs/adr/0004-plane-column-layout.md (replaces ADR 0003 decisions 1-4;
plane-requirements R7-R9a amended): 25 mm column pitch, ~75 mm tall,
slot front end under its own module (F <= 2.0 mm, taller parts on the
plane B side), VBUS on In2, core at the left end, rotating SDA/SCL
channel so columns are identical, INT polled, ID through a per-column
I2C ADC. Decided (user): end cap with a second 30 A hot-swap for N = 6/8
(8 slots draw ~56 A at 38 V), plane mounting holes at the ends only.
N = 2/4: narrow end strip (~8 mm) with the right-hand holes. Parts
(user, 2026-10-28): node power Degson DG128 2-pole screw terminal
(C711349, user makes the cables to the node's DC-ATX converter), front
panel JST GH 1x4 (C189895), ID ADC ADC121C027 (C2670157), 25 mm pitch;
plane ~72 mm tall. Open: confirm the DG128 drawing (depth, rising
clamp, side entry). Column schematic
STARTED (2026-10-28): power/pp-48/ (new project; engine copied from
pp-48-2s/tools/sch plus Block.tie for local-label ties), `tools/gensch.py N`
(N = 2/4/6/8) writes pp-48.kicad_sch + sheets/column.kicad_sch (one file,
N instances, refs +100 per column). Column = PP-48-2S slot front end /
INA238 / enable chain / OV latch unchanged, plus SO1-SO4 + J3 aux socket,
TCA9535 (C130204, 0x20; P0 out OFF LCLR RUNOFF PWRD RSTD DISARM, P1 in PGD PG LQ
LED OVK, INT unused), ADC121C027 (0x51, ADR0 GND; KiCad symbol
ADC101C021CIMK is pin-equal), Q5 on the module RUN pin, segment pull-ups,
DG128 terminal J1, GH J2. Slot ON / node LEDs dropped (tank). Slot latch U3
set by OV_KILL, INA238 ALERT (straight onto OVK, R25 gone) and the
PGOOD-loss trip Q6; blanking = arm FF U10 (set while PG and PGD high via
Q8 / Q9, cleared while PGD low), DISARM (P10, Q7 pulls PGD low) around
RUNOFF (user 2026-10-28: arm-on-first-PGOOD, DISARM pin). Arm cluster on F
at the left edge (B behind U3 / socket kept free for their escape vias);
U3 OVK / CLRN escape to vias under its body in route_hand.py (KRT could
not get out between the +3V3 and LQ pins). Firmware: set the INA238
power limit and ALATCH at boot (reset value never trips); set DISARM
before RUNOFF; cause = INA238 DIAG_ALRT POL, else OV_KILL or PGOOD loss
(not told apart). Expander map now P10 DISARM out, P00 free. 2026-10-28: slot OVLO R5 / R6 124k / 4.99k (64.6 V,
60.9-68.5 V worst case, module 67.5 V), D1 SMBJ60A kept (SMBJ64A
clamps at 103 V); values only, board synced, DRC unchanged. ERC: 4 dangling COLn_SDA/SCL labels (core not drawn) + DG128
footprint missing from pp48.pretty (pmmount.py now also writes the host
mount footprints there). Cable-side NODE cap dropped (user). J1 pins: 1 GND, 2 +19 V (pin 2 under
S4). PCB DRAFT for review: pp-48.kicad_pcb, 2 columns (50 x 72 mm), placed
by tools/place.py (one column table, copied +100 refs / +25 mm), unrouted,
no core. pcbkit.toml (4L jlc04161h-7628, no corner holes); flow: gensch ->
netlist -> mkboard -> outline -> setrules -> place.py. DG128 footprint
hand-written in pp48.pretty from the Degson spec numbers (verify on a
sample). Column 1 ROUTED (2026-10-28, after the placement rework by signal flow)
and copied: expander U5 in the middle with its pins reassigned by board
side (schematic U5 description has the map: P17 OFF, P16 PGD, P15 LQ,
P14 LCLR, P13 OVK, P12 PG, P11 RUNOFF, P10 DISARM, P05 PWRD, P06 RSTD,
P07 LED), enable chain + latch right of it under the LM5069, ID ADC /
RUN FET / pull-ups around the socket, photoMOS + opto back on B lower
left. Flow (pcbkit.toml header): place.py -> route_hand.py (group "hand":
power pours, shunt vias, gate, INA238 Kelvin, In2 channel + taps, +3V3
trunk, GND pours F / In1 / B, "column-edge" rule areas) -> pcbkit
krt-route (plane pass In2 VBUS only) -> route_hand.py again (KRT moves
kept copper) -> copycol.py -> gndstitch.py (one via per floating F / B
GND island). GND as pours before routing: KRT skips zone-owning nets, so
no GND tracks (a plane-tapped GND took 640 stubs and broke signal
routes; pcbkit gndpour finds no stitch room under the module). DRC (kicad-cli in
the project dir, --schematic-parity --refill-zones): 0 unconnected, 0
parity, 0 errors / warnings except the 5 core-side channel / +3V3 trunk
ends at column 1's left edge, stored as DRC exclusions in pp-48.kicad_pro
(keyed to track UUIDs: route_hand.py redraws them with new UUIDs, so the
exclusions must be redone after a regenerate, or go away once the core is
drawn). Fixed on the way: starved thermals (U3 pin 1, C4, C10 GND solid,
place.py SOLID), the U3 +3V3 router stub (deleted), last column's trunk
now ends at its tap, module outline is Fab only on pp48 (pmmount
host_outline(silk=False); its silk crossed R8 / R13 / R14 and Q1's gate),
pcbkit silk run. Router copy is column 1 only: 566 items.

## Start here (2026-10-27, evening): L1/L2 APS1510, bench carrier rev 0.2

Next session, in order (state: 8 local commits on master up to this
one, NOT pushed; push only when the user asks):
1. Module U2/U3 (MCP65R46T-1202E/CHY, C116625) and C13 (2.2n, C77025):
   0 stock at LCSC. Find stocked replacements (U2/U3: open-drain
   comparator with 1.2 V reference, SOT-23-6 footprint if possible),
   update schematic + board fields, rerun jlcfab in power/pm-19v-250w.
2. Upload both fab/ sets to JLC, check the CPL rotations in the preview
   (list below), get real PCB + PCBA quotes (replace the estimates in
   the costing section).
3. Aux contacts DONE (2026-10-27, user decision): pogos dropped for a
   2x3 1.27 mm SMT header on the module B side (J2, C41376035) into a
   2x3 1.27 mm SMT socket on the host (carrier J3, C41397112), gap
   7.0 mm with Sinhoo SMTSO2070CTJ standoffs (C2916355). Spec:
   docs/pm-interface.md "Aux contacts"; ADR 0003 decisions 6/7 amended.
   pmmount.py generates PM_Aux_Header_2x03_P1.27 / PM_Aux_Socket_2x03_P1.27
   / PM_Standoff_M2x7_SMTSO (old pads, pogo and M2x6 footprints removed).
   Module: J2 swapped in place, tools/route_aux.py (handroute) moves
   PGOOD's via and adds a GND via between the pad columns; DRC as
   before (16 starved thermals, was 17), 0 unconnected, parity clean.
   Carrier: schematic PG1-PG6 -> J3 (Conn_01x06, pin n = An), board
   rebuilt by the pcbkit.toml flow (8 B.Cu VIN stubs left by the
   second gndpour deleted), DRC 0 errors / 0 unconnected / parity
   clean. jlcfab rerun for both. Still to do: mate one header/socket
   sample at 7.0 mm (contact depths are scaled from drawings, not
   dimensioned); CPL rotations of J2 (module, bottom), J3 and SO1-SO4
   in JLC's preview (a 180 degree error on J2/J3 is harmless, 90 is
   not). Host rule now in the spec: ID open = slot fault.
   Parts from LCSC stock only (user: no global sourcing, no consignment).
4. PM-19V-200W is obsolete (user, 2026-10-27): superseded by
   PM-19V-250W, not for order, no further work (silk never tidied, on
   purpose). Kept in power/pm-19v-200w/ for reference only, see its
   README.md. Any future lower-power module will be a new design.
5. Still open, not blocking a first order: C24/C25 polymer vs ceramic
   (needs the 19 V bus load step), APS1510 L-vs-I curve from COILANK,
   review KRT's VIN_IC / DRVCC->D1 loop right of U1 on the module.

- PM-19V-250W BG2 (2026-10-27): no vias any more. The old Q4 gate via
  sat 0.2 mm from L1's SW1 pad (L1 pad 1 covers all of F.Cu over Q4's
  gate, no better spot within 4 mm); an SW1-BG2 short kills Q4 and U1.
  BG2 now runs on B.Cu only (U1 and Q4 both on B): y 111.45 under L2
  between D2's pads, up the right of Q4 to pin 4, >= 0.375 mm to other
  copper, In2 GND above it. R1's VIN via moved 121.9,111.6 -> 112.2 to
  make room. tools/route_drive.py and route_input.py match the board.
  DRC unchanged (the 17 starved thermals as before), 0 unconnected,
  parity clean. fab/ is stale: rerun jlcfab.
- PM-19V-250W silk (2026-10-28): the "Silk repairs" commit (ecc17fb)
  carried only .kicad_pro changes, no board edits; silk redone here by
  tools/silk_labels.py, which now also places references pcbkit silk
  hid (parts over 5 mm^2, next to their own courtyard, nearer it than
  any other part, 0.6 mm between labels, off part bodies) and keeps the
  screw labels out of the gap between a column's two screws. New: B
  VOUT, C25, C5, C6, C8, D1, R3, C20, C22; C24's moved off C5. Still
  unlabelled (no room): Q1, U2, U3, C1, C2, C7, C21, C23, C9, C11, R11,
  D2, D3 (Fab has them). D1's own outline still clips the bottom edge
  (warning, JLC trims it).
- PM-19V-250W: L1/L2 are now COILANK APS1510M220F (C49261404, JLC
  stock) on the unchanged XAL1510 footprint (fit check below). Silk
  done (tools/silk_labels.py). Controller stays LTC7810 (below).
- Bench carrier rev 0.2 (power/pm-bench-carrier/, docs/power-board.md
  "Bench carrier"): DOSA socket X1 and aux socket X2 replaced by the
  screwed mount: SO1-SO4 standoffs (now C2916355, 7.0 mm) and the aux
  socket J3 (was PG1-PG6 pogos) at pmmount.host_parts(165, 127.5, 0), MOD1 outline;
  JP2/JP3 (sense) and TEMP (R9, TP10) removed, RUN on PG4. VOUT trunks
  4 mm. Flow unchanged (pcbkit.toml header); tools/place.py now imports
  power/tools/pmmount.py. ERC 0, DRC 0 errors / 0 unconnected / parity
  clean (2 terminal silk-edge warnings).
- `pcbkit jlcfab` run for both boards (fab/, gitignored). LTC7810: use
  JLC's stock, no consignment (user decision 2026-10-27): C581067
  LTC7810ELXE, 13 in stock at $32.52, already in the BOM. That caps the
  first module order at 13 boards (or 2 more with C690213, H grade).
  Before ordering: check the CPL rotations in JLC's preview (module U1,
  Q1-Q4, U2/U3, D1-D3, C24/C25; carrier D1, D2, Q1, F1, LEDs), replace
  or source U2/U3 (C116625) and C13 (C77025), mate an aux header/socket sample.
- Gotchas this session: `pcbkit krt-route -h` does not print help, it
  routes the project board in place. The kicad MCP `sch_delete_symbol`
  also deletes every wire ending on the symbol's pins, including long
  bus segments (it cut the carrier's VIN/VOUT buses; restored, then
  edited the .kicad_sch by script instead).

## Earlier (2026-10-27, later): PM-19V-250W cost and parts findings

The routed board (1192e81, next section) is unchanged; this is costing
and part choice, no board edits yet.

Cost per board (BOM: power/pm-19v-250w/production/bom.csv, LCSC prices
pulled 2026-10-27 via wmsc.lcsc.com/ftps/wm/product/detail?productCode=):
- LCSC parts without L1/L2: $49.56 at 5 boards, $44.58 at 100. The
  LTC7810 (C581067) is $32.55 at LCSC with 13 in stock; the user found
  it at $19 at Digikey. With that: parts ~$36 (5) / ~$32 (100).
- Second-largest line: C24/C25 Kemet T523H107M035APE070 polymers,
  $5.67 each ($11.34 per board).
- Estimates, not quotes: PCB + JLC two-sided assembly ~$27-39 per board
  at 5, ~$5-8 at 100. Total with the Digikey LTC7810 ~$70-82 (5),
  ~$42-45 (100); with the inductor swap below ~$65-75 / ~$40.
- LCSC stock 0 on 2026-10-27: MCP65R46T-1202E/CHY (C116625, U2/U3),
  C77025 (C13 2.2n); basic parts C25804, C25744, C1523, C14663 show 0
  at LCSC but JLC basic stock is separate (not checked).

Inductor alternative (JLC library scan, 15-33 uH, ~12,000 parts, via
POST jlcpcb.com/api/overseas-pcb-order/v1/shoppingCart/smtGood/
selectSmtComponentList; LCSC search API is blocked for scripts):
- COILANK APS1510M220F (C49261404): 16.5 x 15.5 x 10.0 mm max, 22 uH,
  DCR 15.8 mOhm max, Irms 14 A, Isat 18.7 A (at ~40 % drop), 303 in
  stock, $2.40. Looks like an XAL1510 clone. JLC also stocks the
  Coilcraft XAL1510-223MED (C3911658) at $17.89, 29 in stock.
- Open on the APS1510: Isat is defined at ~40 % drop (Coilcraft 10-30 %),
  check L at ~12 A (worst-case current limit); absolute maximum 55 V DC
  vs ~41 V across it at 60 V in, ~48.5 V at the 67.5 V OVLO; footprint
  not yet overlaid on pm.pretty's XAL1510 one; immersion compatibility
  of the metal-dust core coating unknown.
- Fit check 2026-10-27 (COILANK APS-F datasheet, LCSC pdf for
  C49261404): APS1510 body 16.5 +-0.3 (along the terminals) x 15.5
  +-0.3 (across) x 10.0 max; bottom terminals 13.2 x 3.2 with a 7.4 gap
  (outer 13.8). The XAL1510 pads (3.18 x 13.2 at +-5.3, outer 13.78)
  cover the terminals almost 1:1, so no footprint change is needed
  (COILANK's own land is bigger: 4.5 x 15.0 pads, 6.0 gap; optional).
  Worst-case body 15.8 x 16.8 sits inside the existing courtyard
  (15.9 x 16.9) at the current L1/L2 positions: 1.45 mm body to body,
  3.1 mm to the top/bottom edges, 0.28-0.4 mm to R9, U2, U3, C27, R6,
  R10 courtyards (same as now), >= 5.3 mm from the screw keep-outs.
  Height 10.0 max is under the 12 mm limit. The datasheet has no L-vs-I
  curve; with Isat = 40 % drop at 18.7 A a soft metal-dust roll-off
  gives roughly 15-17 uH at 12 A (estimate, not data) vs ~17-18 uH for
  the XAL1510-223. Still open: the 55 V rating (48.5 V across it at
  OVLO plus SW ringing), immersion. APS1513 lands on the same pads
  (terminal gap 7.0, 0.2 mm off the inner pad edge) but is 13 mm tall.
- Ruled out: APS1513M220F (13.86 mOhm, 22 A, but 13 mm > 12 mm limit),
  Bourns SRP1513CA-220M (same, $7.34, 22 stock), COILMX MTF1810-220M
  (18.3 mm, does not fit between L1 and L2), 12-13 mm class (22-42 mOhm,
  Isat ~12 A).

Ceramic instead of the polymers (question only, not decided): ripple is
fine with ceramics (~10 mV), but a 6 A step at ~30 kHz crossover droops
~1 V instead of ~0.15 V, the polymer ESR damps the module-cable-node
ceramic LC, and the compensation would need retuning. Options: one
polymer plus 2-4 more 1210 22 uF (~$5 less, ~2x droop); a cheaper 2 mm
class polymer; aluminum polymer cans fail the height limit. Needs the
real load-step size on the 19 V bus to decide.

Controller: KEEP the LTC7810 (user decision 2026-10-27). Cheaper
controllers are all single-phase, which would be another board (new power
stage, one 13 A phase with paralleled FETs, more output caps, all routing
around U1 redone). There is no cheap 2-phase part at 100 V: LM5143 is 65 V,
LM5170 is a bidirectional current controller that needs an outer voltage
loop. The ADR 0003 rule (surges under 100 V, 100 V parts) also rules out
the 80 V LM5148/LM5149 ($1.05, deep stock). Candidates for a possible
single-phase volume revision, JLC 2026-10-27: LM5116 (100 V, HTSSOP-20,
C13755, $2.14, 20,659 stock), SCT82A30 (100 V, QFN-20, C6041259, $2.48,
1,911), LM5146 (100 V, QFN-20, C3188679, $1.96, 46). Saving ~$17 per
board; worth it only at volume, after the first boards show the real
thermals and load steps.

Consignment (explained to the user): buy parts elsewhere, register in
JLC Parts Manager, ship to Shenzhen with spares for attrition (~$20-50
courier), JLC stores them for PCBA. Alternative: JLC Global Sourcing.
With the APS1510 and the JLC-stocked LTC7810 (decided later the same day) nothing needs consigning.

Next steps (ask the user which):
1. Decide the inductor: overlay the APS1510 land pattern on the XAL1510
   footprint, read its L-vs-I curve at 12 A, check the 55 V rating
   margin; if OK, change L1/L2 LCSC field to C49261404.
2. Decide C24/C25 (keep two, one + ceramics, or a cheaper polymer) once
   the 19 V bus load step is known.
3. Replace or source U2/U3 (MCP65R46 out at LCSC) and C13 (C77025).
4. Board finishing: silk + connlabels, review the KRT routes (VIN_IC /
   DRVCC->D1 loop right of U1, comparator cluster), then jlcfab and get
   real JLC PCB + PCBA quotes to replace the estimates above.

## Start here (2026-10-27): PM-19V-250W routed, 0 opens, awaiting review

Found and fixed (user chose both fixes):
- Phase 2's output current ran L2 pad 2 -> SNS2P F.Cu strip along the top
  edge -> R10 at the output end, ~30 mm, necked to 1.5 mm by a redundant
  1.6 mm VIN trace KRT had added on F (it ignores the In1 VIN pour), and
  U1's SENSE2+ was tapped at L2 pad 2, so the strip drop (~6 mOhm, ~80 mV
  at 12.5 A) sat inside the 67 mV sense loop. Now R10 sits upright left of
  L2 pad 2 (pad 1 bridged to L2 pad 2 by a short SNS2P pour), pad 2 feeds
  a VOUT riser and the VOUT strip along the top edge; the strip drop is
  outside the sense loop (still ~4 mOhm / ~0.6 W at full load: a candidate
  for doubling on another layer). No VIN trace on F any more: /VIN is no
  longer a KRT power net (pcbkit.toml).
- Input end ripped up and routed by hand (tools/route_input.py).

Layout now (tools/place.py SMALL table, tools/power.py pours):
- Kelvin taps from the inner pad edges, under the resistor bodies: SENSE2+/-
  from R10 (short, F then B to pins 13/12); SENSE1+/- from R9: pins 1/48
  out under U1's body, F under L2, In1 (SENSE1- in a band between TG1 and
  the Q2 GND vias; SENSE1+ along the bottom edge), F under R9's body from
  vias right of C6/C8 (B under R9 is C5-C8). BG1's via moved to (123.6,
  119.6) to open that In1 band (tools/route_drive.py).
- U1's compensation network on F under U1's left side (VFB/ITH/SS lanes
  from pins 47/46/45 on B to staggered vias); C14 on B in the corner.
  EXTVCC and R6/C12 take VOUT from R10 pad 2; C16/C17 over pins 15/16;
  INTVCC (pins 14, 8, 3) under U1's body.
- RUN and NDRV cross under U1 on In1 (RUN above, NDRV below, the order of
  their pins); RUN to J2.4 via F under L2 and In1 under the VIN strip
  (In1 VIN strip bottom edge now y 104.2); R1's VIN feed on In1.
- Comparators U2/U3 moved to the output end in R10's old spot (F, a hole
  in the VOUT pour), dividers and VAUX zener supply on B right of J2.
  OV_KILL/PGOOD/U2-/U3+/VAUX there are KRT-routed (hand attempts ran out
  of room; KRT's result is short and 45-degree, review it).
- Flow: mkboard -> place.py -> setrules -> power.py -> handroute
  route_drive.py --save -> handroute route_input.py --save -> group_hand.py
  (now groups every non-power track) -> krt-route -> handroute
  route_post.py --save (KRT rips ITH1/C13 despite keep_groups; this puts
  them back) -> handroute route_aux.py --save (J2 header, 2026-10-27)
  -> gndpour -> silk -> tools/silk_labels.py (in place: J1 ref
  hidden, screw nets VIN/GND/GND/VOUT on both sides, J2 ref on B by its
  pads; no room for VOUT on B; no connlabels, it would put J2 on F).
DRC: 0 unconnected, 0 clearance/short; 17 starved thermals (J1 screw via
rings, R7.2, J2.6: connected anyway), silk clean (2026-10-27: 0 overlap,
0 over copper; D1's own outline clipped at the bottom edge, J2's B.Fab
"1" not mirrored), 2 dangling VIN stepping-stone vias at y 107.7 (B backbone
helpers), gndpour placed 0 stitching vias (board too dense for its rules).
Review asks: KRT's VIN_IC / DRVCC->D1 loop right of U1; output-end
supervision routes; the VOUT strip loss.

## Earlier (2026-10-26 night): PM-19V-250W layout in progress

ADR 0003 and docs/pm-interface.md Accepted. Module work in the new
project power/pm-19v-250w/ (pm-19v-200w: obsolete since 2026-10-27,
kept for reference only).
Done, committed:
- Schematic: J1 screw pads (pm:PM_Mount_M2, 1 VIN 2/3 GND 4 VOUT),
  J2 2x3 aux (1 OV_KILL 2 PGOOD 3 ID 4 RUN 5/6 GND), TH1 gone, R16 22k,
  OVLO R4/R5 13.7k/18.2k (38.5 / 67.5 V), R9/R10 7 mOhm (C20608751),
  R8 13k, L1/L2 Coilcraft XAL1510-223 (consign), C24/C25 KEMET T523H
  100u 35V 7360-20 (C2158991) on B. ERC = the 200 W baseline (5 known).
- power/tools/pmmount.py regenerates the mount footprints from the spec
  (polarised: S2/S3 2 mm inward; 180 degrees turned, no screw lines up).
- Board rebuilt from the netlist: tools/place.py (new tables), tools/
  power.py (new pours: In1 VIN feed from S1, GND islands with vias under
  the input caps, VOUT round a GND island to S4). Flow: mkboard ->
  place.py -> setrules -> power.py -> krt-route -> gndpour -> silk.
- U1 area reorganised for hand routing (a80808b): U1 small passives
  0402, VFB/ITH1 parts above pins 45-47, corridor above drive pins
  37-42 and a TG1 lane free (In1 vias go under L1's body, x 115.4-122.2,
  the only F-free spot there), C18/C19 beside SW1/SW2. KRT: 22/32, 14
  opens, all at U1 pins (TG1 TG2 BOOST1 BOOST2 DRVCC INTVCC RUN OVLO
  VIN_IC VFB): the user routes these by hand in KiCad. Then: gndpour,
  silk, connlabels, DRC, jlcfab.
- 2026-10-26 night (5e39037): user asked Claude to route. U1 turned to
  rot 0 and moved to x 114.45; the phase pairs swapped in placement
  only (no schematic change): top pair Q3/Q4/L2/R10 = phase 2, bottom
  pair Q1/Q2/L1/R9 = phase 1, so each drive group faces its FETs;
  power.py zone/via net names swapped to match. Gate drive is hand
  routed by tools/route_drive.py (pcbkit handroute), kept as group
  "hand" ([krt] keep_groups) via tools/group_hand.py. Flow now: mkboard
  -> place.py -> setrules -> power.py -> handroute route_drive.py
  --save -> group_hand.py -> krt-route. KRT leaves 14 opens, all at the
  input end (VOUT, OVLO, ITH1, INTVCC, DRVCC/NDRV pin 10, U2-, U3+, GND
  taps). Supervision passives and U1 small-signal passives are 0402.
  KRT's F.Cu tracks under the inductors and long top-side runs still
  need a review pass.
- Gotcha: a backgrounded `cd dir && pcbkit krt-route` ran in the session
  cwd and routed granite_controller in ~/.cache (stopped at the diff
  step, the board was not copied back). Run krt-route in the foreground
  with PCBKIT_CONFIG=$PWD/pcbkit.toml. `krt-route -h` starts a real run.
Open: LTC7810 typ/max current sense threshold (assumed 67/75/83 mV; only
67 known) - analog.com did not load. Stock of C22793 / C22892 / C31850
not seen (API without stock). Routing result: see below / next block.

## Earlier (2026-10-26 late): documents written, review them

Open questions 1-8 below were answered by the user and steps 1-3 of
the plan are drafted:
- docs/plane-requirements.md (R1-R22)
- docs/adr/0003-plane-tile-and-module-interface.md (Proposed; 4
  review asks at the end of its Implementation Plan: names PP-48-4T /
  PM-19V-250W, tile LM5069-1 vs -2, module edited in place or copied,
  INT wired-OR vs per column)
- docs/pm-interface.md (screw positions and nets, polarised pattern,
  pads, 2x3 aux map, ID table, heights, what the module re-placement
  must clear)
abb9f50 is reverted (797cb1e); pmmount.py lives at tag pm-mount-drawn.

Answers: 1 revert; 2 no DOSA fallback, module free; 3 tile 1x4; 4
node connector split (power 2x3 / HCS, front panel separate); 5 no
1-Wire on the link; 6 aux 2x3, spare = second GND; 7 protection chain
confirmed, reverse polarity by keyed connector only; 8 module 250 W.

Next: user reviews the three docs -> ADR Accepted -> step 4 (module
update, slot column, core column, tile).

## Earlier (2026-10-26 evening): decide on the mount commit first

The last commit, abb9f50 "screwed PM module mount footprints", was drawn
before the decisions it depends on (screw positions, aux map, plane
organisation, 48-60 V input), all of which changed in the discussion
after it. Its boards are NOT clean: plane 245 DRC / 18 unconnected,
carrier 15 / 6, module 142 / 6 (details in the 2026-10-26 mount block
further down). The user has not decided whether to keep it.

Revert point, local tags (not pushed):
  pm-mount-before = 6ce63eb  (boards routed and clean, decision 4 doc in)
  pm-mount-drawn  = abb9f50  (the drawn mount)
To drop it: `git revert abb9f50` (keeps history), or, while master is
not pushed, `git reset --hard pm-mount-before` (ask first).
master is 5 commits ahead of origin, nothing pushed today.

Decisions made in the discussion (2026-10-26, not yet in an ADR):
- Mount: screwed module, M2 into SMT standoffs on the host, pogo pins on
  the host for the aux signals pressing on flat pads under the module.
  JLC places one part per designator: one part per standoff / pogo pin.
  Parts found: standoff Sinhoo SMTSO2060CTJ C2915628 (M2 x 6, 5.56 body,
  3.6 pilot 1.53 long); pogo Xinyangze YZ130115073P-01 C5157258 (2 mm
  base, 7.3 free / 5.5 compressed per the listing, no drawing: sample).
- The module is no longer DOSA in anything but its 58.4 x 22.9 outline
  (no pins, own aux block, non-isolated). Screw positions are free and
  should follow the module layout, not the DOSA corners (the DOSA pin 3
  spot sits in the gate drive; no clear spot at the input end exists
  with the current placement). Write a module interface spec (outline,
  screws and nets, pads, aux block and map, 6 mm gap, part heights both
  sides) and generate all footprints from it.
- Input 48-60 V: OVLO to ~66-68 V on module (R3-R5) and plane (LM5069
  divider), plane trips first. Keep the 100 V parts (bus surge clamp
  must keep transients under 100 V). Recheck slot clamp D1 SMBJ60A
  (60 V standoff = top of range).
- Plane: vertical modules, one slot per column, all columns identical
  (route one, copy: KiCad 10 multichannel repeat layout or a pcbkit
  script). VBUS bus along the top, node connector at the bottom edge,
  core (MCU, bucks, link, I2C mux) as its own column. "Up" is as drawn.
  4-slot tile; 8 slots = two tiles, each with its own MCU.
- Column to core interface: VBUS, GND, 3V3, SDA_n/SCL_n (TCA9548A mux
  in the core, same addresses in every column), INT_n (open drain), ID_n.
  Per column an I2C GPIO expander (TCA9535 class) for the slot control
  and status lines; OV latch stays local hardware.
- ID stays analog (option "a0"): resistor on the module, 10k pull-up and
  100n in the column, trace to an MCU ADC pin (1k series). Open = no
  module.
- TEMP dropped (submerged modules sit at fluid temperature); per slot
  the INA238 die temperature is free. Fluid temperature: the controller's
  three 1-Wire connectors (maybe a DS18B20 per tile via the link cable).
- SDA/SCL dropped from the aux. Aux shrinks to 5 contacts:
  OV_KILL, PGOOD, ID, GND, RUN.
- OV_KILL threshold 22.7 V: probably OK, depends on the nodes.
- Energy per node, if wanted later: INA228 (energy accumulator) is
  believed to be pin-compatible with the INA238; check before use.

Open questions, for the user:
1. Keep or revert abb9f50 (tags above).
2. Off-the-shelf fallback: does it matter that a commercial eighth
   brick (e.g. 24 V trimmed to 19.2 V, needs a TRIM footprint) could be
   soldered into the plane? If yes: keep DOSA pin holes on the plane and
   put the screws / pogos of our module where they avoid them. If no:
   the module is free.
3. Tile shape: 1x4 (~155 x 130 mm, all columns same orientation, even
   cooling, connectors on one edge; recommended) or 2x2 (~100 x 220 mm,
   top row in the bottom row's warm fluid). Depends on the pod envelope
   and how planes sit in the box (6x8 or 8x8 slots per box).
4. Node connectors (now Molex Mini-Fit Jr 2x4 39-28-1083: 2x +19 V,
   2x GND, PWR_SW, RST_SW, PLED+/-): cable or direct mating, power and
   front-panel signals in one connector or split, latching / mating
   cycles, which edge, and the immersion fluid (connector plastics and
   plating compatibility).
5. Link cable: does it carry a 1-Wire line for a per-tile DS18B20?
6. Aux block shape for 5 contacts (1x5 or 2x3) and where on the module.

7. Protection without fuses (fuses are rated in air: cooled in fluid
   they blow late or not at all, arc in the fluid, and cannot be
   replaced in the tank). Proposed chain, confirm:
   | Box supply / branch | breaker or fuse OUTSIDE the fluid | by hand |
   | Tile input | LM5069 + INA238 (or I2C hot-swap LM5066I / LTC4282, check stock) | software / auto-retry |
   | Slot input | LM5069 + INA238, OV latch | software |
   | Module output | buck current limit; PGOOD-loss -> slot latch (with start-up blanking); INA238 ALERT above ~210-220 W -> latch | software |
   - Plane F1 (tile input fuse) -> tile hot-swap: shunt ~1.5 mOhm for a
     30 A class limit, 2 FETs in parallel; reset by pulling UVLO low
     (expander + FET, as on the slots), LM5069-1 latch-off or -2 retry.
   - The core (MCU, expander, mux, link, 3V3 buck; 12 V aux buck
     preferably too) must be fed from BEFORE the tile hot-swap, or a
     tripped tile kills the MCU that has to reset it.
   - Plane F2 (12 V aux 1.5 A fuse) -> drop; LM5164 (1 A) limits on its
     own (check: hiccup or continuous limit); AUX_SNS shows a short.
   - Reverse polarity was F1 + D1; LM5069 does not block reverse: keyed
     input connector, or an ideal-diode controller + FET (~25 A path).
   - Optional upgrade: eFuse on the module's 19 V output (~15 A, for
     ~20-24 V; part not chosen) for an exact per-node limit.
8. Module power class: nodes (Halo Gorgon) peak ~180 W = 9.5 A at 19 V,
   the 200 W module has ~10% headroom. Proposal: size the module for
   ~250 W (same LTC7810 two-phase, ~6.6 A per phase, current limit
   ~18-20 A; recheck FETs, inductors, sense resistors, compensation at
   full load). The module current limit cannot be lowered (boost peaks).
   Plane at 250 W per slot:
   - Slot input 5.5 A at 48 V (~7 A at 38 V UVLO): shunt, LM5069
     (15.7 A limit), BSC070N10NS5 (~0.35 W), INA238 (~25 mV of 41 mV):
     all fine as they are.
   - Slot output ~13 A, up to 18-20 A in a fault until the latch acts:
     node connector needs 3 contacts per polarity (Mini-Fit 2x5 / 2x6)
     or Mini-Fit HCS terminals; cable 14 AWG (or 3x 16 AWG per
     polarity). NODE copper: in the column layout VOUT screw to
     connector is only 15-25 mm: wide pours on both outer layers, 15-20
     stitching vias, solid (no thermal spoke) connections on standoff
     and connector pads; 2 oz not needed for NODE.
   - Tile VBUS: 4 x ~265 W = ~22 A at 48 V, ~28 A at 38 V (box 13-16 kW
     at 12-16 tiles): 30 A class tile input connector, bus bar or 2 oz
     copper for VBUS along the top (that is where heavy copper matters),
     bus TVS still keeping surges under 100 V.
   - Standoff joints: a clamped M2 joint is < 1 mOhm (~0.2 W at 20 A);
     use lock washers so the clamp does not relax.

PLAN FOR NEXT SESSION (agreed 2026-10-26): the plane gets a full
redesign, the module an update. Nothing is ordered. Stop drawing; write
the requirements down first (today's churn came from finding them
during layout: mount -> aux -> screw positions -> module interface ->
columns / tile -> I2C -> protection -> power class).

Carries over unchanged (rearranged only): slot front end (LM5069,
shunts, pass FET, INA238, OV latch, enables; already 15 A class, covers
250 W), the LM5164 bucks, node front-panel interface (photoMOS, opto),
G070 MCU and pinout work, the JLC part numbers / stock checks, and the
tooling (gensch.py slot block per column, relink, syncfields, DRC
pipeline, pcbkit).
Redesigned: board organisation (vertical columns, 4-slot tile, core
column), control interface (I2C mux + expander per column), protection
(no fuses, tile hot-swap, core fed ahead of it), power distribution
(30 A VBUS, NODE copper, connectors), module mount (screws, pogo,
interface spec), placement and routing (one column, copied).
Module: update only (OVLO, drop TEMP / SDA SCL, aux block, screw
positions, maybe 250 W sizing); the LTC7810 core stays.

Steps, documents first:
1. Requirements, one page: node power (180 W peak, Halo Gorgon), input
   48-60 V, slots per tile and per box (6x8 / 8x8), immersion
   constraints (no fuses, no wet electrolytics, connector materials vs
   fluid), what must work with the MCU dead, serviceability (quick
   swap), box-level protection (breaker outside the fluid).
2. ADR for the plane tile and module interface: the decisions above
   plus the answers to open questions 1-8.
3. Module interface spec: outline, screw positions and nets, pad sizes,
   aux block and map, 6 mm gap, part heights both sides. All footprints
   get generated from it (power/tools/pmmount.py at tag pm-mount-drawn
   is a starting point if kept).
4. Then design, in order: module update -> slot column -> core column
   -> tile (route one column, copy).
Most of the content for 1-3 is in this section already.

## Earlier: start here (written 2026-10-25 for the next session)

State: PP-48-2S (power/pp-48-2s) is schematic-complete, routed, DRC 0
errors (5 warnings: 4 starved_thermal at R107.2 U201.5 U102.1 C203.2,
1 silk_edge at J1), ERC 0, board fields in sync with the schematic
(drc --schematic-parity 0 mismatches). Nothing is ordered.
granite_controller master was pushed 2026-10-26 (in sync with origin).
~/Electronics/pcbkit main is in sync with origin
(github.com/delandtj/pcbkit). Push only when asked.

The pipeline, in order, whenever the schematic changes (all from
power/pp-48-2s/):
  python3 tools/gensch.py                         (root + sheets/*)
  kicad-cli sch erc --severity-all pp-48-2s.kicad_sch
  cp pp-48-2s.xml <scratch>/old.xml
  kicad-cli sch export netlist --format kicadxml -o pp-48-2s.xml pp-48-2s.kicad_sch
  python3 tools/schcheck.py <scratch>/old.xml pp-48-2s.xml --map <scratch>/map.txt
  pcbkit relink pp-48-2s.xml pp-48-2s.kicad_pcb --save   (--allow-shorts
      only when pins move nets inside a part; then cut the old copper
      first with a handroute plan, see tools/handroute/81-*.py)
  python3 tools/syncfields.py pp-48-2s.xml pp-48-2s.kicad_pcb
  kicad-cli pcb drc --severity-all --schematic-parity --format report -o <scratch>/drc.rpt pp-48-2s.kicad_pcb
The .kicad_sch files are generated output: edit tools/sch/blocks/*.py
or tools/gensch.py, never the sheets. If KiCad has the project open,
reload before saving from the GUI (the board and sheets changed on
disk several times on 2026-10-24).

2026-10-26: pp-48-2s.kicad_pro (solder_mask_to_copper_clearance 0.005,
STEP export path) and fabrication-toolkit-options.json are committed.
power/*/*.step and power/*/production/ are now gitignored (regenerable;
the production/ export on the laptop was made BEFORE the field sync, so
its bom.csv has old values and 92 empty LCSC cells: regenerate it, or
use pcbkit jlcfab).

2026-10-26, JLC stock check (live JLCPCB search; the lookup script was
a scratch file, the API is POST
https://jlcpcb.com/api/overseas-pcb-order/v1/shoppingCart/smtGood/selectSmtComponentList
with {"keyword", "currentPage", "pageSize"}):
- U3 changed from STM32G0B1CBT6 (0 in stock, every LQFP-48 G0B1 at 0
  or <20) to STM32G070CBT6 (C529338, 2041). Pinout checked against the
  KiCad symbols and embassy's stm32-metapac data: identical for every
  pin in use (I2C1 PB6/PB7, I2C2 PB10/PB11, ADC PA0-7/PB0-1, HSE
  PF0/PF1, SWD), pin 10 is plain NRST (was PF2-NRST). Pins 29 and 32
  are not bonded on the G070, so S7_OFF / S7_LCLR (8-slot plane only)
  moved to pins 37 (PA15) and 48 (PB9). Lost: FDCAN. ADR 0001 and
  power-board.md updated. 2-slot board: only U3's value and LCSC
  changed, DRC as above.
- Still a problem: INA238 (C2868250) 0 in stock (plan was consigned /
  Mouser); INA237AIDGSR C2864837 is pin-compatible, 50 in stock, 10x
  the offset. L2 SRR1260-680M 0 in stock: swapped to Sumida
  CDRH127/LDNP-680MC C2452974 (5987; 92 mOhm typ, 2.6 A rated).
  Datasheet land pattern 2.9 x 5.4 pads, 7.0 gap, 12.8 outside = the
  L_12x12mm_H6mm pads exactly (centres +/-4.95), kept that footprint.
  It is 8.0 mm tall (SRR1260: 6.0); nothing above it on the plane (L2
  is clear of the X101/X201 brick outlines).
  Thin: L1 SRR1260-330M 95, C338133 615 (6 per board), MCP23017 812.
- The 58 parts without LCSC: all passive values stocked (mostly
  extended); F2 one-shot 046801.5NRHF C151143; Q101/Q201
  BSC070N10NS5 C534364 (19567); J101/J201 Molex 39281083 C293503
  (listing says right angle, check); J1 Phoenix 1715721 only 6 in
  stock, MKDS 1,5/2-5,08 C5183929 (956) is the stocked one.
- PM-19V-200W LCSC pass (fields in the hand-drawn schematic, synced to
  the board with pp-48-2s/tools/syncfields.py; ERC/DRC unchanged, parity
  0): 52 of 58 parts. Flagged: U1 LTC7810ELXE C581067 only 13 at JLC
  (~$31; consign from ADI/DigiKey); U2/U3 MCP65R46T-1202E/CHY C116625 0
  in stock (the -2402 2.4 V ref variant has 90, but the dividers assume
  1.21 V); C20-C23 GMK325BJ226MM-P C778721 is X5R (no 22u 35V X7R 1210
  at JLC). Left empty, decisions: L1/L2 XAL1010-223 not at JLC (no
  22 uH >= 12 A in 10x10 there either: consign Coilcraft, or SRP1265A-220M
  C2041465 13.5x12.5 = new footprint); C24/C25 100u 35V polymer: no D
  case (7343-31) part, KEMET T523H107M035APE070 C2158991 is H case
  (7360-20, new footprint); J1/J2 pins hand-fitted.
- Brick pins (DigiKey research 2026-10-26): module small pins Mill-Max
  3136-3-00-80-00-00-08-0 (tin) / -15- (gold): .040" body .145" below a
  .078" flange, .180" tail, wants a .044" (1.12 mm) hole, our J1 drills
  1.3 / 1.9 are ~0.2 mm loose. No stock .062" pin with a .100" shoulder
  and .145" body found (4357-0-00-80-00-00-03-0 has .084" below the
  flange). Carrier receptacles: 0331-0-15-15-18-27-10-0 (DK ED90084-ND,
  ~$0.44 @100, 32k stock, flange 2.29, height 3.81) and
  9372-0-15-15-23-27-10-0 (DK ED1048-ND, ~$0.80 @100, 80k stock, accepts
  1.14-1.65 mm, flange 3.0, height 3.05). J2 1.27 mm: no long-tail
  header found (Mill-Max 850 tails 2.9-3.1 mm).
- kicad-cli pcb drc --schematic-parity needs an absolute board path,
  or the schematic load asserts and parity is skipped silently.

NEXT, in the order I would take them:
1. Parts: 58 of 174 footprints still have no LCSC number (the CA
   caps, the brick socket pins, Molex, photoMOS alternatives...).
   `grep -c` the xml or run jlcfab and read its missing list.
2. LM5164 ripple values: 3V3 CA 1.5n -> 1.8n or 2.2n (under the Eq 24
   minimum), CB 100n X7R vs TI's C0G 56-330 pF design. Table in
   tools/sch/blocks/bucks.py, then the pipeline above (values only,
   no relink needed, syncfields is enough).
3. 15 A class check of the slot front end: shunt (two 7m 2512 in
   parallel = 3.5m, 15.7 A limit), pass FET SOA against the LM5069
   power limit, docs/power-board.md "Per slot, numbers for the 15 A
   class".
4. pcbkit jlcfab -> BOM / CPL, compare with production/.
5. Module side (power/pm-19v-200w): the J2 aux header tails must
   reach the plane across the brick pin shoulder standoff (long-tail
   1.27 mm pins or a taller socket on the plane); pick the brick pin
   part number. docs/power-board.md "Mounting on the carrier".
6. 8-slot plane: the MCU pin table has ADC inputs for four slots
   only (S5-S8 ID / TEMP dangle); needed before gensch.py 8 is real.
7. Cosmetic: three wire crossings on the slot sheet, four on the
   link sheet.

Question that came up at the end of 2026-10-24 and may come back:
"what are the pins on the DOSA module place". Answer: the module PCB
has 13 holes (J1 = 8 DOSA brick pins, J2 = 5 aux pins of our own),
shouldered Mill-Max style pins are soldered into them, and the plane's
X1 (8 holes) and X2 (7 holes, 2 reserved for I2C) take those pins;
X1 and X2 are turned 180 together on the plane, geometry checked
against the module board on 2026-10-24. Plane nets: X1.1 OUT, X1.2
RUN NC, X1.3 X1.4 GND, X1.5-7 NC (no remote sense on the module),
X1.8 NODE; X2 OVK PG ID TEMP GND SDA2 SCL2.

## Session (2026-10-24, evening): schematic generator rewrite

ADR 0002 built and committed: tools/gensch.py now writes a root sheet
plus sheets/{input,bucks,mcu,link,expanders,slot}.kicad_sch, drawn
blocks with wires, power symbols at the pins, hierarchical labels for
the nets that leave a sheet; the slot is one file instantiated N
times. Engine in tools/sch/ (kicad.py emitters, draw.py Block with
wire / port / power / lint), blocks in tools/sch/blocks/, checker
tools/schcheck.py, `pcbkit relink` in ~/Electronics/pcbkit (committed
there, not pushed). ERC 0 with --severity-all. schcheck: every (ref,
pin) -> net identical to the old flat netlist; 71 nets renamed (sheet
path names, e.g. /S1_OUT -> /Slot 1/OUT); 4 expected field
differences (J101/J201 Value "NODE", INA238 description). The routed
board was relinked in place: 174 paths, 71 nets, DRC unchanged (0
unconnected, the 4 starved_thermal + J1 silk_edge). power.py and the
handroute plans carry the new names. Regenerate twice = byte
identical. N=8 generates and passes ERC except S5..S8 ID/TEMP (the
MCU pin table has ADC inputs for four slots; pre-existing).
Built by four opus subagents (engine, checker, relink, blocks) under
the coordinator; the ADR's "Built as" section lists the deviations.
The block authors found things in the pin tables that looked wrong.
Items 1-3 below are FIXED (tables, schematic, board; commit "four
fixes"), 4 was checked and left, 5 is open:
1. Every LED is reversed: Device:LED pin 1 = K, pin 2 = A, but D2 D3
   D4 D102 D103 D202 D203 have the resistor node on pin 1 and GND on
   pin 2 (anode to GND). None will light. Fix = swap the two nets per
   LED in the tables; on the board the LED footprints then need a
   180 degree turn (pad 1 / pad 2 swap places, the tracks stay).
2. LM5164 type 3 ripple injection: tables have CA from INJ to FB and
   CB (100n) from FB to VOUT. The datasheet figure has RA SW -> node,
   CA node -> VOUT, CB node -> FB. As tabled the 100n shunts FB to
   VOUT. Check the datasheet figure; if confirmed, swap the far ends
   of C5/C6 and C12/C13 and rework those four caps on the board.
3. Slot Q4 (MCU latch clear driver) is dead: its gate LCLR_D has only
   the pull-down; the MCU's Sn_LCLR goes straight to the latch /CLR
   node (and Q4's drain). Either the MCU should drive LCLR_D, or Q4 /
   R12 go. On the board S1_LCLR runs MCU -> latch today.
4. Brick X1 SENSE+ / SENSE- are NC; many DOSA bricks want remote
   sense tied to the output. Check PM-19V-200W.
5. The 8-slot plane has no MCU ADC pins for slots 5-8 ID / TEMP.
Fix status: 1 done (nets swapped, LEDnn_K -> LEDnn_A, the seven
footprints turned 180 degrees, plan 80). 2 done: TI SNVSAU4D Table 6-1
/ Figure 7-1 confirm RA SW -> node, CA node -> VOUT, CB node -> FB;
C5/C6 and C12/C13 swapped places on the board and rewired (plans 81,
82). 3 done: Sn_LCLR now ends on the Q104/Q204 gate + R112/R212, the
latch node is /Slot n/CLRN (plans 81, 83). 4 checked: the PM-19V-200W
module leaves brick pins 5-7 unconnected (its schematic and
docs/power-board.md line 592), so X1.5 / X1.7 stay NC. DRC after all
of it: the same 5 warnings, 0 unconnected; schcheck: schematic and
pp-48-2s.xml equivalent; identity relink: no change.
Value notes from the LM5164 datasheet check (not changed): the 3V3
buck's CA 1.5n is 5 % under the Eq 24 minimum of 1.58n (1.8n or 2.2n
would do; ripple at FB about 22 mV); CB 100n X7R meets the ">=" but
TI designs CB for ~75 us settling with C0G (56 pF at 12 V, ~330 pF at
3V3): revisit CB. CA parts have no LCSC number yet.
tools/syncfields.py ported to the KiCad 10 API (HasField / GetField /
SetField by name; GetFieldByName is gone) and run: 108 Value / LCSC /
Description fields on 174 footprints synced from pp-48-2s.xml, fields
hidden; kicad-cli drc --schematic-parity now reports 0 mismatches.
Run it after every relink (netlist, then relink, then syncfields).
Also open: the slot sheet keeps three unavoidable wire crossings
(OUT to the INA238 over SENSE / GATE), and the link sheet four
(J2 -> J3 chain). Cosmetic.
NEXT: CA / CB values, the LCSC numbers (58
of 174), MOSFET / shunt sizing for 15 A, jlcfab.

## Session 2026-10-24 (afternoon): J2/J3 move, silk, connector labels: PP-48-2S routed, DRC 0 errors

The PC powered off at the end of the 2026-10-23 session (krt-reroute's
GND pass sat 3 h in a "KiCad-oracle" leg before that). Nothing on disk
was lost: the scripts write straight to the project. What was lost were
the pre-route board copies and DRC reports in the session scratchpad
(/tmp), hence the rule: keep board checkpoints under ~/.cache/pcbkit or
commit WIP boards before long router runs. Committed as 1311ae7 (WIP
checkpoint: placed, power copper, gndpour, one KRT pass).

Then the 4 opens KRT left and the 2 clearance hits were closed by hand
with `pcbkit handroute`; the plans are in power/pp-48-2s/tools/handroute/
(run in number order after krt-route + power.py + gndpour, see the flow
comment in pcbkit.toml):
- 10: +3V3 to C203.1 (KRT's GND F.Cu chain around C203 removed, the pour
  takes it; via beside C203 down to the +3V3 PWR trunk at y 162.8).
- 20: /FB2 to C13.1: the +12V tap via sat between C12.2 and C13.1; moved
  to the right of C13.2 (B.Cu link), FB2 is a straight F.Cu track.
- 30: /S1_LQ to U103.5: KRT's GND tracks under U103 removed, via between
  the pad rows, PWR west to the existing S1_LQ PWR run at x 133.8.
- 40: S1_PGD diagonal shifted 0.1 mm east of the S1_OUT corner (0.149 ->
  0.22 mm).
- 50: /S1_ID to U3.11 (MCU): OSC_OUT's via moved up 0.5 mm, S1_ID via at
  the pad's inner end under the LQFP body (0.12 mm from the pad, tent
  it), PWR down x 226.1 and west along the empty y 133.3 lane to the
  X102.3 via. NOTE: the via sits under the MCU body; fine for JLC, but
  check the mask on the fab preview.
- 60: `pcbkit prune` ate the +3V3 pad stubs of U103.8 and U203.8 (far
  end free, junction mid-track); 60 puts them back. Run 60 after prune.
Silk and connlabels run (silk: 52 references placed, 122 hidden; labels
for the 9 connectors, pin legends on J1, J4, X102, X202). pcbkit
connlabels was fixed for this board (commit in ~/Electronics/pcbkit,
not pushed): connectors with the pins along y (J1 left edge, J2-J4
right edge) got all legends on one spot; outline rectangles (the brick
socket) blocked everything inside them.
J2 / J3 moved 1.7 mm inboard (and 0.5 / 0.6 mm up, courtyards: J5 + H2
above J2, C26 below J3) so their pin legends fit between the body and
the board edge (plan 70-j2-j3-left.py; a 1 mm move was not enough: INT
is 2.1 mm wide and connlabels keeps 0.3 mm to the edge; moving them
towards the isolators only shrinks the gap the legends wanted). The
pads landed on the F.Cu corridor between the isolators and the old pad
column, so CTRL_INT / CTRL_SCL / CTRL_SDA / EXP_IRQ / LED_RUN / the
CTRL_GND via to C26 / the J3.1 feeder were rerouted by hand (comment
block in the plan). pcbkit handroute got a ('move', ref, (dx, dy)) op
for it. Legends now on all of J1-J4, X102, X202. J2 / J3 names are the
bare "J2" / "J3": "J2 CTRL IN" fits nowhere (1.8 mm between the two
bodies, J5 / H2 above J2, diagonals below J3).
State: DRC 0 unconnected, 0 clearance, 0 dangling, 0 silk overlap; 4
starved_thermal warnings (R107.2, U201.5, U102.1, C203.2: one pour
spoke, pad is connected) and 1 silk_edge_clearance (J1's own outline
at the left edge). NEXT: the LCSC numbers still missing (58 of 174),
MOSFET / shunt sizing for 15 A, jlcfab.

## Session 2026-10-23: power plane architecture (docs only)

Discussion only, no hardware or tools touched. Written into
docs/power-board.md, section "Power plane: PP-48-xS":
- The carrier board is the "power plane": one design in 2, 4 and 8
  slot sizes (6 = depopulated 8), 48 V only, one slot kind (eighth
  brick, 15 A plane-side front end). Mains / 220 V modules were
  discussed and dropped; inductive measurement discussed and rejected
  for DC slots (percent-of-full-scale error at 4 A), the front end's
  shunt meters every slot bus-side.
- One STM32 per plane (G0B1 candidate) as telemetry aggregator and
  command relay, one I2C address per plane (proposal 0x30-0x37), one
  register map for every plane type. SUPERSEDES the 2026-10-21 "no
  MCU on the power board" decision. Safety stays in hardware: enable
  pins pulled to ON, MCU pulls low for OFF, OV cut is a hardware
  latch, stagger by the MCU degrades to all-on. Rules listed in the
  doc.
- The controller is plane-type agnostic: enumerates planes, reads
  type / slot count / map version, exposes slots. Future plane types
  for larger loads, never a second slot kind on this plane.
- Decision 9 taken: J2 grows to 7 pins (SDA/SCL reserved, unpopulated
  on rev 0.1). The bench carrier's 5-pin X2 stays.
- Node control moves to the plane (decision 6): PWR/RST photoMOS and
  PLED sense per slot, one Mini-Fit Jr class cable per node from the
  slot; primitives and the power-cycle sequence on the plane MCU,
  policy on the controller. Next controller rev sheds the node
  section; rev C unchanged until then.
- Controller supply (decision 8 closed): 12 V always-on aux output on
  every plane, OR-ed from two planes when several; never from slot 1's
  brick (rejected: controller downstream of a switched slot). Rev C's
  J3 takes it as is.
- Front end part chosen (decision 7): LM5069-2 (switch, 55 mV current
  limit, power limit, auto-retry; LCSC C111822, $3.70 at 100, in
  stock) + INA238 (16-bit monitor, +/-5 uV, +/-0.1 %, 16 addresses;
  not at LCSC, Mouser stock) on one 3.5 mOhm shunt. Rejected: ADM1272
  (end of life), LTC4286/4287 (price, not at LCSC, 48-QFN), LM5066I
  (12-bit telemetry +/-3.5 to 6 %, misses the 2 % requirement, $8.58).
  INA228 is the drop-in upgrade when LCSC has stock. Datasheet
  extracts used for this are not in the repo (scratchpad only).
- ADR docs/adr/0001-48v-power-plane.md ACCEPTED 2026-10-23: TLV
  message format over I2C (CRC-8, global tags), one Mini-Fit Jr 2x4 node
  housing, STM32G0B1, primitives on the plane / policy on the
  controller. Next: power/pp-48/ KiCad project (core + slot sheets),
  2-slot board first.
- STARTED power/pp-48-2s/ (2-slot plane): tools/gensch.py generates the
  flat schematic (187 symbols, every net a label at the pin, power nets
  as global labels anchored to power symbols + PWR_FLAGs at the sheet
  bottom); ERC 0 violations; netlist exported; pcbkit mkboard/outline
  (150 x 80 mm, 4L)/setrules run. pp.kicad_sym = PM_Brick_Socket (from
  the carrier) + TLP176AM (from the controller); pp.pretty/
  Brick_Eighth_DOSA_Plane = socket pattern with 1.5 / 2.05 mm holes for
  soldered brick pins. Values: LM5164 3V3 (41.2k RON 200 kHz, 33 uH,
  86.6k/49.9k, type 3 ripple injection 453k/1.5n/100n) and 12 V (100k
  300 kHz, 68 uH, 453k/49.9k, 453k/2.2n/100n, TI example), EN/UVLO
  1M/52.3k = 30 V; LM5069: 2 x 7 mOhm 2512, UVLO 143k/10k (38 V), OVLO
  240k/10k (62 V), RPWR 13.7k (~50 W), CT 220n; OV latch 74LVC1G74
  (/PRE = OV_KILL, /CLR = 100k/100n RC + MCU 2N7002), 2N7002s on
  UVLO for OFF and latch; INA238 A1/A0 straps 0x40 + slot - 1; MCP23017
  per 2 slots (0x20+), GPA = odd slot, GPB = even slot, bit order PWRD
  RSTD PGD PG LQ LED; MCU pins in the generator's mcu_nets table.
  Pass FET BSC070N10NS5 as placeholder (SOA open). NEXT: tools/
  place.py (brick sockets, node connectors on one edge, bus terminal,
  MCU corner), tools/power.py pours (VBUS, S*_SENSE, S*_OUT, S*_NODE),
  route, LCSC numbers (INA238, LM5164, STM32G0B1CBT6, ISO1640, ISO7721,
  MCP23017, 74LVC1G74, TLP291, Mini-Fit, JST PH, crystal, inductors).
- Open: MOSFET and shunt for the LM5069 at 15 A, OV latch part, node
  connector and cable, aux buck and OR-ing, plane input/fuse, outline,
  ID table, STM32 part and bootloader, controller-side plane discovery.

## Session 2026-10-22: PM-19V-200W routed, tools reinstalled

Machine was rebooted after this session; nothing of the state below
lives outside git. Everything is pushed (granite_controller master
fe73f87 and later, pcbkit main).

- PM-19V-200W board (power/pm-19v-200w/): the 4 U1 opens hand-routed,
  gndpour run, VIN neck at J1.1 widened (pour polygon in tools/power.py
  and on the board), J1.3 F.Cu island stitched, silk tidied, via-in-pad
  check done. DRC: 0 unconnected, 0 clearance, 0 silk; only the 7 old
  via_dangling items remain. Details in the "State (2026-10-22)" bullet
  under the module section below. Next for the board: bench values
  (MOSFET, inductor, compensation), pin part and standoff for mounting,
  then `pcbkit jlcfab`. Later the same day: big "19 V" silk legend
  on both sides, and a 24 V variant recipe (both in the module section
  below).
- Carrier interface: docs/power-board.md got a "Mounting on the
  carrier" section (DOSA pins, carrier holes, soldered not socketed,
  J2 absent on a fallback brick). Pin 1 chirality of the DOSA footprint
  checked against the SynQor NQ90 and Artesyn drawings: correct.
  CORRECTION (later the same day): that section first said the carrier
  pattern is the module's J1 mirrored / on the B side. Wrong: module
  and carrier are both viewed from above, the host pattern is the same
  as the module's, unmirrored. Fixed in the doc.
- Bench carrier drawn: `power/pm-bench-carrier/` (schematic, board,
  pcbkit.toml, tools/place.py, tools/power.py, tools/legend.py,
  carrier.kicad_sym, carrier.pretty/Brick_Eighth_DOSA_Socket). 130 x
  55 mm 2L: DOSA socket with Mill-Max 0331 / 9372 solder-mount
  receptacles, 1.27 mm aux socket, screw terminals in/out, fuse, TVS,
  bulk caps, Kelvin test points at the socket pins, VIN/VOUT/OV/PGOOD
  LEDs, 5 V aux rail (10k 1W + zener), ID/TEMP pull-ups + test points,
  ON/OFF jumper, sense solder jumpers. ERC 0, DRC 0 errors (2 silk
  edge warnings from the terminal blocks), 0 unconnected. Details and
  open points (module J2 pin reach, no OV input cut-off) in
  docs/power-board.md "Bench carrier". The schematic was written by a
  generator script in the session scratchpad (not kept: the
  .kicad_sch is the source now; edit it in eeschema). Board flow is the
  comment at the top of its pcbkit.toml. Note the order: gndpour runs
  BEFORE krt-route (tools/power.py puts the GND zones in the kept
  group, KRT then skips GND as a plane net: no GND tracks), and again
  after it to refill and restitch. LCSC numbers added to the 20 SMD
  parts (schematic LCSC field and board footprint field), jlcfab run:
  BOM/CPL filled; D1, D2, Q1, F1 and the LEDs have no rotation entry in
  pcbkit's table, verify in the JLC preview. F1 is now 10 A (0451010.MRL,
  C44479; the 8 A nano2 is not at LCSC). Next: `pcbkit jlcfab`, LCSC
  numbers, order with the module.
- Tools: pcbkit and KRT v0.23.1 reinstalled on this machine (see
  "Tools and gotchas"); pcbkit gained a side-aware `silk`, and
  `handroute` / `view` (the scripted hand-routing loop and the
  all-layer region picture used this session). Bench board 1 USB
  problem (below) still not looked at.

## Session 2026-10-21: power expansion, first port module

Bench: board 1 stopped enumerating on USB at the start of the session
(-71 "device not accepting address" on hub port 1-1.2, also no ping on
192.168.64.115). Hub reset, port power toggle and xHCI rebind did not
help: it needs a physical replug / power cycle (user powering the host
off). Not looked at since; first thing to check next session. Console
without espflash: `python -m serial.tools.miniterm --raw --rts 0 --dtr 0
/dev/ttyACM0 115200`; MQTT log topic `granite/bench/granite-cb374b/log`.

Power expansion (docs/power-board.md, all decisions dated there):
- Link to the controller: galvanically isolated I2C on J8, isolator on
  the power board, board side on its own 3.3/5 V. No MCU on the power
  board. No power logging on the controller ever: it measures and
  publishes on MQTT, a backend (RRD or TSDB, open) stores.
- Direction (thinking stage): 48-54 V bus (design for 40-60 V in), board
  in the fluid, each port = common front end (48 V class hot-swap +
  metering, default ON) + per-load port module (own connector,
  hardware-fixed Vout and OV cut, self-ID). LTC4282 is out at 48 V
  (LM5066I / ADM1272 / LTC4286-7 candidates). 50-80 W conversion loss per
  frame is significant to the user; doc compares whole-chain losses.
- Production controllers move to 16 MB ESP32-C6 modules after testing.
- Cost per port (rough): 1-port module ~$30-35 at volume (LTC7810 ~$14
  of it, LCSC C581067 out of stock); 4/8-port boards ~30-40 % less per
  port by running each LTC7810 channel as its own single-phase port.
  Open decision: ports per module.

First port module PM-19V-200W, KiCad project `power/pm-19v-200w/`
(OBSOLETE since 2026-10-27, superseded by PM-19V-250W; history only):
- Schematic (rev 0.1, wired, A3): LTC7810 two-phase 200 kHz/phase, 19.0 V
  (180k/10k), UVLO 38 / OVLO 62.7 V, gate drive 10 V, EXTVCC = VOUT,
  spread spectrum off; independent OV_KILL (>22.7 V) and PGOOD (>17.3 V)
  comparators (MCP65R46) on a 4.7 V zener rail from VIN. Values are first
  estimates (MOSFETs BSC070N10NS5, XAL1010 22 uH, 8 mOhm sense,
  compensation). Netlist checked against the intended nets.
- Board: 58.4 x 22.9 mm DOSA eighth-brick outline, 4 layers (In1 signal,
  In2 solid GND), pm.pretty/Brick_Eighth_DOSA (pin positions from the
  SynQor NQ90 drawing; pin-1 chirality checked 2026-10-22 against the SynQor NQ90 and Artesyn drawings: matches, see power-board.md).
  Scripted flow, all re-runnable: `pcbkit mkboard` -> tools/place.py ->
  `pcbkit setrules` -> tools/power.py (outer power pours, SW/GND/VIN via
  fields, backbone tracks inside the pours so KRT sees them as one node;
  group "power", kept by krt-route) -> `pcbkit krt-route` /
  `krt-reroute`.
- State (2026-10-22): the 4 U1 opens (OVLO, INTVCC, ITH1, TRACK/SS1)
  hand-routed with a scripted plan (pcbnew python: delete KRT segments
  by coordinate, add H/V/45 tracks and vias, refill zones, kicad-cli
  DRC on a scratch copy, loop until clean). DRC: 0 unconnected, 0
  clearance; only silk and the gndpour stitch "dangling" vias remain.
  None of the four closed by adding copper alone, so neighbours moved.
  Right column (pins 8-10): OVLO and DRVCC each got a via at the pad
  end (119.4, 116.95 / 117.75); OVLO continues on In1 to a via by R5,
  DRVCC links on F.Cu to the D2.2 via moved to (119.8, 116.3); BOOST2's
  via moved above D2.1 (121.05, 117.7) so INTVCC's pin-14 wraparound
  could shift east between the two new vias; pin 3 goes straight to
  C10.1 and the pins 4-7 GND tie ends in a new via (119.5, 114.95)
  under a TEMP/VAUX shift; SW2's F.Cu and SW1's In1 diagonals moved
  east. Top row: ID's via left the band above the pins (now 111.3,
  110.6, In1 at y 111.2); BOOST1 pin 40 exits inward to a via in the
  ring (112.68, 113.7), In1 at y 113.85; SW1 pin 41 takes the lower
  channel lane (113.85); BG1's via moved up to (119.3, 112.3), In1 at
  112.5; VFB1 takes the upper band lane into pin 47, ITH1 the lower
  lane west to a via (114.2, 110.6), In1 under the TG1 via, via on the
  R8-C14 track; TRACK/SS1 goes inward, west along the channel to a via
  (113.85, 113.25), In1 east at y 113.03, via under C15.1. VAUX got a
  second via (108.6, 110.0) for its north branch. `pcbkit gndpour` run
  after that (F.Cu/B.Cu GND pours, 7 stitch vias): DRC 0 unconnected,
  0 clearance; the 7 via_dangling left are old (5 VIN field vias at x
  136-140, BOOST1 at 106.0,110.1 and 124.5,110.9), plus one new
  starved_thermal on J1.3 (F.Cu pour makes an isolated island at the
  VIN neck). VIN neck at J1.1 widened the same day: the B.Cu VIN pour
  polygon (tools/power.py ZONES and the board) now dips to y 108.3 for
  x <= 108.6, so the pour wraps under C3.2 (about 1.35 mm, plus the
  leg beside D1/the DRVCC track) instead of the single 0.8 mm KRT
  track; J1.1's pour is no longer an island. The J1.3 starved_thermal
  (F.Cu GND pour island by pin 3, fenced by OVLO/RUN/BOOST1/BOOST2
  F.Cu tracks) got a GND stitch via (102.0, 118.6; not in the
  gnd-stitch group, so a gndpour re-run keeps it). Silk: `pcbkit silk`
  run (now side-aware, see pcbkit): 17 refs placed, the rest hidden
  (U1, Q1, Q3, C1-C5/C7, C20/C21: no pad-free spot; Fab keeps
  ${REFERENCE}); J1's 0.12 mm pin-label text widened to 0.15. DRC
  after all this: only the 7 old via_dangling (VIN field x 136-140,
  BOOST1 at 106.0,110.1 and 124.5,110.9). Via-in-pad check done: the
  only via in an SMD pad was KRT's SNS1P plane tap at (117.3, 111.5)
  inside L1.2 (with 2 mm stubs on F.Cu and In2); removed, the second
  SNS1P via at (117.9, 111.8) outside the pad already links L1.2 to
  U1 pin 48. No via-in-pad left. KRT relaxed min via drill 0.3 ->
  0.2 (fine for JLC 4L).
  Copper: ask 2 oz outer or 1 oz inner (10.5 A return on In2 0.5 oz).
- Silk (2026-10-22): a large bold "19 V" legend on both sides, so the
  rating is readable on a module out of its carrier. F.SilkS at
  (117.6, 120.0), size 4.2 x 3.2 mm, 0.5 mm stroke, in the strip under
  L1 between J2 and C28/R11 (L1's reference moved above its courtyard
  to 119.5, 104.5 to make room); B.SilkS at (144.3, 113.3), 3.6 x 2.8
  mm, 0.45 mm, mirrored, in the strip between the R14-R16 row and
  C5/C6. Both are board-level PCB_TEXT items (not footprint fields):
  `pcbkit silk` leaves them alone, a `pcbkit mkboard` from scratch
  loses them. Vias are tented, so silk over vias is fine; DRC after:
  still only the 7 old via_dangling. A voltage variant changes this
  text too.
- 24 V variant (PM-24V-200W), not started, recipe worked out
  2026-10-22. Same PCB, same footprints; the output voltage is fixed
  in hardware on purpose (no Trim; the DOSA trim convention is +/-10 %
  so 19 V could not reach 24 V anyway, and a runtime-adjustable Vout
  would decouple the independent OV cut from the output, which the
  port-module rule forbids). Parts that change:
  - R6/R7 (LTC7810 VFB, VOUT = 1 V x (1 + R6/R7)): 180k/10k ->
    232k/10k = 24.2 V (230k for 24.0 V exactly). C12 feed-forward
    across R6: 47p -> 39p (keeps the zero near 9 us).
  - R12/R13 (OV comparator, 1.21 V x (1 + R12/R13)): 178k/10k (22.7
    V) -> 226k/10k = 28.6 V. Forgetting this kills a healthy 24 V
    module.
  - R14/R15 (PGOOD): 133k/10k (17.3 V) -> 169k/10k = 21.7 V (90 %).
  - R16 (ID): a different value, so the controller sees a 24 V module
    (ID table still to define, power-board.md).
  - C20-C23 output ceramics: 35 V X7R 1210 -> 50 V parts (DC bias at
    24 V, and they must hold 28.6 V until OV_KILL acts). C24/C25
    polymers 35 V are at 69 % of rating: acceptable, 50 V if a part
    fits.
  - Silk "19 V" -> "24 V" on both sides, schematic title, project
    name.
  Unchanged and checked: duty 40 % at 60 V in, 63 % at the 38 V UVLO;
  EXTVCC at 24 V well inside the 65 V limit, but the EXTVCC LDO drops
  14 V instead of 9 V at the gate-drive current (about 0.5 W instead of
  0.3 W in the LTC7810, thermal check on the bench); inductor ripple
  about 3 A pk-pk per phase at 54 V with 4.2 A per phase at 200 W (22
  uH fine, 33 uH for the same ripple ratio); current limit stays about
  14 A DC = 340 W, so either change R9/R10 8 mOhm -> 12 mOhm (about
  9.5 A DC) to keep a 200 W class module or let the front end's power
  limit do it; compensation (R8, C13, C14) is a bench item either
  way. Bench carrier: nothing changes, set the load OVP for 24 V.
- Tried 2026-10-21 and dropped (683ed2a, reverted): U1 parts pinned in
  pin order, R3/R1/TH1 to the left edge: fresh route 6 opens, but TH1
  then sits away from the hot parts; with TH1 back near L1/U1 a fresh
  route gives 12 (TEMP crosses the controller). Kept from it: gate,
  boost and DRVCC router width 0.4 -> 0.3 mm in pcbkit.toml (0.4 cannot
  leave U1's 0.3 mm pads at 0.5 mm pitch with 0.2 clearance; KRT necks
  down only plane taps). Rerouting the 4 opens at 0.3 gives 5, so the
  board stays at its 0.4 routing.
- KiCadRoutingTools updated 2026-10-21 to v0.23.1 (was 5622 commits
  behind); prebuilt grid_router downloaded, deps refreshed, every flag
  pcbkit passes still exists. Its JSON_SUMMARY in the route log now
  names blockers per failed net ("blockers") and pads sealed by
  same_net_pad_clearance. 2026-10-22: this machine got a fresh setup
  (pcbkit cloned to ~/Electronics/pcbkit from github delandtj/pcbkit,
  `~/.local/bin/pcbkit` symlink to its bin/pcbkit; KRT v0.23.1 checkout
  at ~/Electronics/krt/KiCadRoutingTools, venv ~/Electronics/krt/venv
  with --system-site-packages for pcbnew 10.0.7, requirements.txt
  installed, grid_router built from source with CARGO_TARGET_DIR
  unset). The old stale-pip-shebang note no longer applies. The `gh`
  CLI token on this machine is rejected ("Bad credentials"); git over
  ssh works, so clone/push with git, or run `gh auth login`.

## Next session: rev C bring-up, continued

Rev C boards arrived 2026-10-16. Board 1 is on the bench: USB-C to this
host (/dev/ttyACM0 when the devboard is unplugged), Ethernet on the bench
LAN, **no 19 V yet** (no JST-PH plugs on hand; ordered). It runs entirely
from USB.

Board 1 identity (secrets in firmware/board-cb374b_recovery_token,
gitignored, mode 600):
- device id granite-cb374b, base MAC 90:64:9b:cb:37:48, Ethernet MAC
  ...:4b, DHCP 192.168.64.115, mDNS granite-cb374b.local
- admin password: `deadbeef` (also in firmware/board-cb374b_recovery_token; 5 failed
  logins = 60 s lockout). Make an API token for scripted tests (POST
  /api/v1/session, then POST /api/v1/security/tokens); the values of the
  existing ones are not kept anywhere.
- running ota_1 (valid, master 2026-10-20 with the rules fixes);
  ota_1 holds the previous build. Modbus TCP is enabled (allow
  192.168.64.99/32).

Done on board 1 (2026-10-16 .. 19):
1. Power and USB: enumerates, C6 v0.2, 8 MB flash, no eFuses burned.
2. `hwtest` example: U14/U15/TMP1075 answer (0x20/0x21/0x48), press
   deadline drops GPIO10 (659 ms for 600 ms) and resets U14, U15 sense
   reads, 1-wire and external I2C come up empty, status LED patterns seen.
3. Ethernet: link, DHCP, SNTP server from option 42, mDNS, /id on 80 and
   443, cert fingerprint matches the console, 0.8 ms ping.
4. OTA rollback: good image pushed over HTTPS -> ota_0 pending -> valid
   after an authenticated request; panicking image -> ota_1 -> bootloader
   rolled back to ota_0 ("last invalid ota_1", boot reason panic).
5. MQTT: bench broker (below) over TLS + password; staged section
   auto-confirmed on connect; status/state/event/log all publish.

Firmware fixes found by the board (all on master):
- 2076c02: SPI2 had no DMA (64-byte cap broke every W5500 frame); port-80
  httpd stack 6144 overflowed on /id.
- SNTP: lwIP drops the option 42 servers of a DHCP ACK unless "servers
  from DHCP" was on before it arrived; SNTP was started after the
  address, so it never synced. Now started in bring-up, before the
  interface starts (net.rs start_sntp_early, also in wifi_dev).
- 8419e1f: ESP-IDF app version came from git describe (25 chars) and
  overflowed esp-idf-svc's 24-char FirmwareInfo::version, so every OTA
  slot read failed (ESP_ERR_INVALID_SIZE); now CONFIG_APP_PROJECT_VER,
  checked against the crate version in build.rs. esp_idf_svc::ota
  "Dropped" spam filtered to Warn.

Bench MQTT broker: `firmware/tools/mqtt-broker.sh <ip> [user ...]` sets
up mosquitto as the systemd user service `granite-mqtt` (8883 TLS with a
local CA + password on all interfaces; 1883 anonymous on 127.0.0.1 only).
State in ~/.local/share/granite-mqtt (ca.crt for the board's MQTT page,
users/<name> holds each password). Users: granite-cb374b (the board),
bench (host-side tools). Board 1 publishes under granite/bench/granite-cb374b.
Watch: `mosquitto_sub -h 127.0.0.1 -v -t 'granite/#'`.

Bench gotcha: `espflash monitor` (even `--no-reset`) connects through the
ROM loader and can leave the chip halted in download mode. The W5500
keeps the switch link LED on, so the board looks connected but answers
nothing. For a passive capture use a plain reader (e.g. `picocom` or
`cat /dev/ttyACM0` after `stty`), and only use espflash monitor when a
reset is wanted.

Next steps, in ADR 0001 bring-up order:
1. MQTT: done 2026-10-20. `cmd` round trip with `ack/<id>` works
   (config_get). `config_set` of the mqtt section (site bench -> bench2)
   over MQTT: ack "staged" on the old topic, `online:false` there, client
   rebuilt and online under bench2 within 4 s, no reboot. With
   auto_confirm_on_connect off the section was reverted at exactly 300 s
   ("not confirmed in time") and the client went back to bench, uptime
   continuous; with it on, both directions confirmed on connect. Host
   tools can use the anonymous 127.0.0.1:1883 listener (no password).
   Bench admin password is `deadbeef` (dev only, fine in the open);
   API token `bench-2026-10-20` exists, value only in that session's
   scratchpad. SNTP from DHCP
   option 42 works since the fix below (the bench dnsmasq now hands out
   162.159.200.1; for sites, run an NTP server on the site router).
   Design point for the fleet ADR: MQTT `ts` is monotonic ms since boot
   by definition (granite-core msg.rs); fleet logs will want a wall-clock
   field too.
2. Actuator: done 2026-10-20. Raw 10 s `press` on node 1 over MQTT:
   ~100 ohm (100R series + photoMOS) across J11 1-3 for PWR, OL
   otherwise; RST the same on 2-3. Deadline: an image built with the
   bench-only `deadline-test` feature (relays.rs: release() stalls 8 s)
   and a 2 s press: meter showed ~2.5 s then OL (esp_timer deadline =
   press + 500 ms slack, U14 reset by GPIO10), the task woke 8 s later,
   logged "press deadline fired", the action failed with
   `expander_fault`, a `fault`/`press_deadline` event went out and the
   fault bit cleared itself 1 s later. Normal image back on ota_1.
3. OTA: done 2026-10-20, with event gaps (below). Pull over MQTT
   (`ota` with url + sha256; host served the image over HTTPS with the
   bench broker's server.crt, which the board trusts through the MQTT
   CA): started, downloading every 10 % (1.7 MB in ~6 s), verified,
   reboot, valid ("expanders, link and the broker"). Probation timeout:
   t_validate_s 120, broker stopped at 90 % and no authenticated HTTPS:
   "not confirmed within 120 s (expanders=true link=true broker=false
   https=false)", marked invalid, bootloader back to ota_1 ("last
   invalid ota_0"). t_validate_s back to 600; a second, normal pull left
   the board on ota_0 (same normal build as ota_1), valid.
   OTA event gaps, all FIXED and verified on board 1 2026-10-20:
   - `ota` command ack: the worker resolves a pending `ota` on the
     `verified` / `failed` event ("verified, rebooting into the new
     image"). `reboot` and `factory_reset` ack "rebooting" on accept.
   - Lost events: the event bus keeps the first 32 events of a boot for
     the first `subscribe_replay` (the MQTT worker), and the worker
     holds up to 64 events while it has no session and sends them on
     connect. `pending_verify` now arrives before `valid`.
   - `rolled_back`: the failing image writes its verdict to NVS
     (ota/rb_why); the image the bootloader falls back to emits
     `rolled_back` on its first broker session ("ota_0 not confirmed
     within 120 s (expanders=true link=true broker=false https=false);
     version 0.1.0; now running ota_1") and records the slot's ELF sha
     in ota/rb_seen, so it goes out once. A rollback after a reset or
     crash gets "did not confirm (reset or crash before its probation
     ended)" (seen in the console after a hard reset).
   - Cut-off events: `planned_reboot` calls `mqtt::flush` (up to 3 s):
     the worker marks a flush ticket done once the events and replies
     queued before it are handled and the esp-mqtt outbox is empty. The
     pull's `verified` event and ack went out 0.7 s before the reboot.
   OPEN, intermittent: twice the board hung on the first boot of a
   freshly uploaded image (16:27 and 16:59, both upload + /reboot, no
   console reader). Console stopped mid-line at ~871 ms, right after the
   port-80 httpd registered "/id"; no network. A hard reset (RTS via
   pyserial, not espflash) recovered it through a bootloader rollback.
   Not reproduced in 3 new-image boots + 3 reboots without a reader.
   ESP-IDF's USB-JTAG VFS write drops after 50 ms, so a blocked console
   is not proven. Field risk: an image that hangs early never runs its
   probation timer, and nothing resets it unless the task watchdog sees
   it. FIXED 2026-10-20 with a hardware probation deadline: the
   bootloader's RTC watchdog stays on into the app
   (CONFIG_BOOTLOADER_WDT_DISABLE_IN_USER_CODE; app side only, no
   bootloader reflash); confirmed images switch it off at the top of
   main, a probation image keeps it (60 s early, then t_validate + 60 s)
   until it confirms. Verified on board 1: a probation boot armed at
   120 s (t_validate 60), confirmed at 17 s, no reset by 154 s; a
   `boot-hang-test` image (bench feature: hangs at the top of main while
   on probation) was reset by the watchdog 59 s after boot, rolled back
   to ota_0, which reported `rolled_back` on MQTT. Boot reason reads
   `int_watchdog`. The cause of the hang itself is still unknown.
4. Modbus TCP: done 2026-10-20 (bench client: a stdlib Python script,
   raw MBAP; pymodbus/mbpoll not installed). Enabled through `sec.modbus`
   (staged, confirm needed) with allow 192.168.64.99/32; left on.
   Verified: every table matches /status (board 26.25 C, uptime, link,
   mqtt, probes 0x8000, fault flags 8 = VIN window on USB, fw 0x0001,
   map 1); exception 2 for any address outside the map, 3 for qty 0 /
   too large / bad command word / bad coil value, 1 for an unknown
   function (a PDU under 5 bytes, e.g. FC 7 or a 4-byte FC 43/14, is
   closed instead: rmodbus' MBAP minimum); coil/command writes become the
   same commands as MQTT (on: accepted -> power_on_timeout without a
   motherboard; reset on an off node refused); allow-list refuses,
   disable closes the port, max_conn 4 holds.
   Fixed on the way (all verified on board 1):
   - unit 0 / 0xFF were rmodbus "broadcast": a write was EXECUTED with
     no reply, so a client (Modbus TCP says send 0xFF) retried and
     pressed again. Now served as this unit, request unit echoed.
   - holding register 9 stayed `accepted` forever; the server now
     follows action_done / action_failed of its last command (2 -> 4
     seen for power_on_timeout).
   - lwIP socket table was 10: Modbus got 2 connections, and on ENFILE
     the listener was dropped and rebound. Now 20 sockets, and ENFILE /
     EMFILE backs off without dropping the listener.
   FIXED (found here, not Modbus): every bearer-token request ran
   PBKDF2 (20k) per stored token: 3.4 s per request, and three parallel
   ones reset the board through the task watchdog (the KDF starved the
   idle task); parallel logins would do it without credentials. Now
   tokens are `s256:` SHA-256(salt || token) (old PBKDF2 ones rehashed
   on first use), and the hand-written PBKDF2 sleeps one tick every 500
   rounds (a 1 ms sleep is a busy-wait in ESP-IDF's usleep; 10 ms is a
   real vTaskDelay). Verified: token request 0.43 s, unknown token
   0.42 s, login 2.5 s; 6 bogus tokens + 4 logins in parallel queue for
   24 s with no reset while Modbus and MQTT keep answering. Bench
   tokens now: bench-2026-10-20 and bench-fast (values only in that
   session's scratchpad); the lost ota-test token was deleted.
5. Rules: done 2026-10-20. Explained to the user; three fixes, all
   verified on board 1 (rule set and node sense restored afterwards):
   - a rule's force_off is a safety action (`Fired::request`): force
     (acts on an `unknown` node) and preempt (a busy node's job ends
     `failed: preempted`, its relay opened first). Bench: a 10 s RST
     press on node 1 preempted by a board_temp > 20 C rule, then an 8 s
     PWR force_off (node 1 sense `ignore` for the test). Host tests
     cover the unknown-state case (no way to make a node unknown on the
     bench).
   - `missing: ignore|trip` per rule; shipped rule 1 (probe_max) trips,
     so no probe answering forces all off after 30 s. Bench: rule_fired
     with value null after the hold.
   - the dispatcher and sense threads are under the task watchdog
     (ADR said so, nothing did it). Bench: `dispatcher-hang-test`
     feature hangs it on probe_scan; reset 10.05 s later, boot reason
     task_watchdog. Six parallel logins plus MQTT commands: no reset.
     The watchdog log names the task `pthread` (Rust thread names do
     not reach FreeRTOS).
   Still not tested with real inputs: dry_in (short J10 1 to G),
   node_on (needs a motherboard), probes.
6. Once plugs arrive: 19 V on J3 (VIN sense, trim), DS18B20 probes
   (3-wire only; fault bit 2 with a configured absent probe), dry
   contacts on J10, a real motherboard on a node connector (PLED level,
   docs/controller.md item 4).

Fleet backend (discussed 2026-10-20, no decisions yet): tens to
hundreds of containers with tens of controllers each, MQTT, "always
reachable". Human-facing parts will be Geomind/Hero. The user is talking
to the developer of granite_code/granite_metal_provider_and_broker
(empty today; its source is geomind_code/my_metal_provider_and_broker:
a per-site provider with PDU power control and PXE, plus a marketplace
broker - no MQTT, metrics, logs or uptime history). Strawman for the
ADR: the site provider hosts the container's edge broker and gains a
"granite controller" power driver next to the PDU drivers; a separate
DC-side fleet service keeps the registry, node uptime history, metrics,
logs and a command API with an HTTPS fallback path. Firmware impact
already known: a broker failover list (one host today) and a wall-clock
field in MQTT messages. Write the ADR only after that conversation.

Open nits seen on the board:
- /api/v1/firmware `slots` lists only the next slot, size 0, empty
  version; `validate_left_s` stays null while pending.
- Every status poll logs ESP-IDF's `E esp_ota_ops: ota data invalid`
  while otadata is blank (gone on this board after the first OTA); an
  option is to have ota::info() skip the boot-slot query when blank.
- hwtest's first read_leds/read_dry runs before the sense poller's
  first read and logs "not present"; its messages assume a bare devboard.
- PUT /api/v1/security/mqtt-credentials returned
  an empty body although it worked.
- `probe_scan` is still a logged TODO (1-wire re-scan not wired).
- `config` "staged" event has detail null when staged by an MQTT
  `config_set` (the HTTP path says "confirm within N s").
- `security` events (login, token_created) carry peer "0.0.0.0": the
  HTTP layer does not pass the client address through.
- `fault` and `action_failed` events from a stalled tick carry the `ts`
  of the tick start (accepted + 2.0 s in the deadline test), not of the
  moment the fault was seen (8 s later).

Bench gotcha (2026-10-20): the host's xHCI controller 0000:7b:00.0 died
(`HC died; cleaning up` in the kernel log) with the board on its hub.
The port kept powering the board, but after a software reboot the board
never came back on the network until the controller was rebound
(`echo 0000:7b:00.0 | sudo tee /sys/bus/pci/drivers/xhci_hcd/unbind`,
then `.../bind`), which also power-cycled it; the same image then
booted in seconds. No `/dev/ttyACM0` at session start = check
`journalctl -k` for this first. Passive console capture that survives
re-enumeration: a loop of `stty -F /dev/ttyACM0 raw 115200; cat`.

Firmware docs: firmware/docs/adr/0001-firmware-architecture.md,
firmware/README.md, firmware/docs/gaps-2026-10.md (all 14 closed).
`cargo run -p granite-sim -- serve` runs the real core and page over
fakes for page work without a board.

Decided (user, 2026-10-09):
- Code lives in firmware/ in this repo.
- Node control: everything - power on/off, button press, long press
  (forced off), reset, power cycle with delay, staggered power-on of the
  8 nodes. Node state read back from the power LED sense.
- Network loss / standalone: configurable default states plus local
  rules (e.g. temperature threshold -> action), persisted on the board.
- Security is in scope: signed firmware updates, authenticated API.

Decided (user, 2026-10-10):
- Rust on ESP-IDF confirmed.
- Northbound: MQTT (logging, monitoring, control) + HTTPS setup page.
  Modbus is required too (Modbus TCP on the controller, RTU to ducks
  later; "maybe in some way over that" is an open question in the ADR).
- Boards are submerged after configuration: preconfiguration and full
  reset must work with only network access; the user notes each
  board's MAC. The ADR covers this (commit-confirmed network changes,
  OTA self-validation + factory partition, per-device recovery token).

Background on the ESP-IDF choice:
- Rust on ESP-IDF (esp-idf-svc, std): ESP-IDF's W5500 MAC-raw driver +
  lwIP, two-slot OTA with rollback (8 MB flash), NVS, HTTP server. User
  knows ESP-IDF. Bare-metal esp-hal + Embassy (embassy-net-wiznet) was
  the alternative; rejected for now because OTA/rollback is less mature
  and a sealed, submerged board needs safe remote updates. Put hardware
  access behind traits so a later move stays possible.
- Firmware scope from docs/controller.md: 8 relay channels via MCP23017
  (IOCON.ODR = 1 on every expander at boot, defined state while in
  reset), power LED sense, 1-wire temperature probes, external I2C
  (software I2C on pins 6/7 unless LP I2C works from the HP core - open
  item 3), dry-contact inputs, radio off, console moved off the probe
  pins, USB as service/recovery port. Later: RS-485 ducks (Modbus RTU),
  power board via J8 (LTC4282 EEPROM provisioning, auto-retry, disable a
  channel after repeated faults).

## Boards ordered

ORDERED at JLCPCB 2026-10-09 (user): rev C, 199 mm, HRO USB-C, from
fab/ regenerated that evening (commit df7f4d1). Waiting for the boards;
bring-up when they arrive.

Last change before the order: C36 (1n/2kV Bob Smith cap, 1812) KEMET
C1812C102KGRACTU C2167446 (141 left at JLC) -> Yageo CC1812KKX7RDBB102
C118019 (26k), same footprint. Basic-part alternative if it runs out
again: C9196 1206B102K202NT (1206, needs a footprint change).

State 2026-10-09, branch eight-node-expander:
- J2 is now HRO TYPE-C-31-M-12 (C165948; the GCT USB4105-GF-A was down to
  140 at JLC). Commit c0d9b0e. Rear fan-out re-laid (D+ join behind the
  pads, CC straight back to vias, VBUS 0.5 mm on B.Cu).
- Board shortened 250 -> 199 mm (tools/compact.py): power, Ethernet and
  MCU blocks unchanged with their routing; everything right of x 134.8
  re-placed and rerouted by KRT. Top edge J6 | J7 | J9 | J11-J14, bottom
  J8 | J10 | J15-J18. U14 over U15 next to the relays; U16/U17 in the band
  between the relay halves (inputs towards their connectors); relay
  columns at 13.6 mm pitch.
- Checks: ERC 0; DRC 0 unconnected, 0 parity, violations: 2 U1 antenna
  silk (intended), J2 differs from library (silk dropped, GND pads solid),
  single-spoke thermals on THT GND pins J8.4 (as before) and J5.3 (both
  also on the In1 plane). Vias in pads: only the 4 U1 pad 29 thermal vias.
  Inner planes carry no tracks (KRT's redundant In1/In2 tracks removed).
- Silk: pin legends on all connectors except J9/J10 (no room between
  U14/U15 and the connectors; names are there).
- The previous 250 mm board with the GCT USB is tag rev-c-usb4105.
- fab/ (gitignored) regenerated with pcbkit jlcfab after the C36 swap:
  BOM 63 lines / 198 parts, CPL 198 placements (32 rotation-corrected).
  fab/granite_controller-jlc-order.zip bundles Gerbers zip, BOM, CPL and
  the rotation list; jlcfab.py does not build it, re-zip by hand.
- J2 3D model: 3dmodels/HRO_TYPE-C-31-M-12.step (EasyEDA), board-only.
- J8: stays DNP (user, 2026-10-09).

## Repo state

- Documentation site (installer/operator, mdBook) in site/: `mdbook build`
  or `mdbook serve` in site/, output site/book/ (gitignored). Written
  2026-10-10 from README, ADR 0001, controller.md and granite-core; the
  Modbus map and the Home Assistant page are included from firmware/docs.
  Not hosted anywhere yet (a GitHub Pages workflow was not added; the
  user decides on hosting).
- `master` holds all current work (rev C). On 2026-10-20 it was
  fast-forwarded to the old `eight-node-expander` branch, which was then
  deleted, and the colleague's upstream (rev A, STM32) was dropped as a
  remote: the designs have diverged. GitHub still marks the repo as a
  fork until the user detaches it. Push only when the user asks.
- Remotes: `origin` = github.com/delandtj/granite_controller (fork),
  `upstream` = github.com/LeeSmet/granite_controller (colleague, Lee
  Smet). No PR to upstream yet: the user wants to discuss more first.
- Untracked, keep out of git: `W5500_ds_v110e-*.pdf` (datasheet the
  user dropped in the root), KiCad lock files.

## What the board is now (rev C)

19 V-powered controller (PoE until 2026-10-07) for one frame of 8 Strix
Halo motherboards, fully submerged in dielectric fluid (single-phase now, maybe
two-phase later; materials chosen for two-phase). Details and pin
map: docs/controller.md.

- ESP32-C6-WROOM-1-N8 (8 MB, OTA headroom; N16 drop-in) + W5500 SPI Ethernet (replaced STM32H563 +
  LAN8742A). PoE dropped: J3 19 V input -> PTC/TVS/Schottky ->
  LMR51430 buck -> 5 V, HR911105A plain magjack; TLV62569 3V3 unchanged.
  All parts carry LCSC numbers for JLC assembly.
- 8 relay channels: 16 TLP176AM photoMOS (RST + PWR per node), driven
  by MCP23017 U14 @0x20 on the internal I2C bus, held in reset by
  default (all buttons released if the MCU is not driving it).
- Node power sensing: 5-wire node cable (PWR_SW, RST_SW, GND, PLED+,
  PLED-), 2x TLP290-4 AC-input optos -> U15 MCP23017 @0x21 (internal
  bus) GPA0-7. U15 GPB0-3 read 4 dry-contact inputs (J10). J9 I2C
  sensor port (Qwiic order). VIN_SENSE divider on GPIO5.
- Layout target (user): long strip ~30 mm high along the top of the
  frame: power 30x30, MCU+ETH+USB 30x40 (RJ45 on the top edge, antenna
  toward the bottom edge), probes + J8, then the 8 node connectors.
- External I2C + EXP_nRESET + EXP_INT on a protected 2x6 header J8 for
  add-on MCP23017 modules (0x21-0x27) and the future power board
  (LTC4282 x8 @0x40-0x47).
- Sheets: Power, Ethernet, MCU, Relay channels, Expansion header.
  Generated, then tidied by hand-style layout; netlist verified
  identical across the tidy. ERC 0. PCB regenerated from scratch after
  the 19 V change (162 footprints, 0 parity issues); nothing placed,
  outline 250 x 50 mm (180 x 40 was too dense) with 4 corner M3 NPTH
  holes; first grouped placement done (tools/place.py), unrouted.

## PCB setup already done

4 layers, JLCPCB JLC04161H-7628 1.6 mm stackup (0.2104 mm 7628
prepreg, 1 oz outer, 0.5 oz inner), net classes with widths, diff
pairs from a 2D field solve: ETH 0.16/0.15 = 101R in fluid (Er 2.1),
USB 0.25/0.15 = 89R in air (service port, used out of the fluid).
Confirm with JLC's impedance calculator before ordering.
granite_controller.kicad_dru
(USB-C NPTH exception; the PoE clearance rule is gone with PoE).

## Decisions made with the user

- Fab: JLCPCB for bare board and assembly (changed from PCBWay on
  2026-10-07; the colleague preferred PCBWay). 4 layers. Claude does board setup, outline,
  holes and grouped placement; the user routes critical nets (Ethernet
  pairs, USB, switcher loop, crystals).
- 8 nodes per frame. MCP23017 relay drive, fail-safe via reset.
- MCU: ESP32-C6 (user has S3/C5 experience and likes ESP-IDF).
- Power board (docs/power-board.md): separate 8-channel 19 V board fed
  by two 3 kW supplies; LTC4282 per channel with I2C monitoring;
  default-ON; auto-retry on faults (firmware disables a channel after
  repeated retries); LTC4282 EEPROM provisioned by controller firmware
  over I2C on boot, never storing FET_ON = 0.

## Open items

Controller (docs/controller.md "Open items"):
1. Soak tests (HR911105A magjack, JST housings, J8 header housing).
2. 19 V tap location and fuse on the power board side.
3. ESP32-C6 LP I2C usable from the HP core? (else software I2C stays).
4. ESP32-C6-MINI-1-N4 stock/price.
5. Layout: board outline, connector edges (8 node connectors, 4 probe
   connectors, J8, RJ45, USB-C), mounting holes, assembly side,
   surface finish (ENIG vs HASL). The user said "a lengthy board".
6. New passive MPNs follow YAGEO/Samsung naming but are unchecked
   against distributors.

Power board: PSU model (paralleling, PMBus), node 19 V input connector
(barrel jack too weak for 10.5 A), main fuse location, outline.

## Next likely steps

1. Architecture is being iterated (see "Pod architecture" below): this
   board stays as the integrated controller for small (one-frame) sites.
2. PCB: review fix pass done (see the top of this file); next is the
   independent check, then order prep.
3. Open hardware questions: motherboard front-panel pinout (PLED drive,
   ground switch returns) - user waits for the board doc/STEP; J8 as the
   power-board link (fit by default, keyed connector?); PSU remote control
   (ON/OFF via photoMOS, current/voltage setpoint via I2C DAC with a
   hardware-clamped range) - belongs on the power board.

## Pod architecture (2026-10-08, iterating)

A pod holds 4 nodes up to 9 frames x 8 plus storage, PSUs and more. Idea:
one controller per pod outside the fluid (network, Wi-Fi, bus master) and
a family of "ducks" near the equipment (frame duck, storage duck, PSU
duck, more to come) on RS-485 / Modbus RTU (I2C is board-local only).
Proposed: a common duck core as a KiCad design block (MCU, RS-485, 19 V
front end, unique ID), self-describing ducks (identity + capability
registers), generic channel kinds (contact, binary in, temperature,
analog in/out, switched out). Open: controller location and bus length,
max ducks per pod, polling vs events (CAN), ground bonding across frames,
addressing without DIP switches. Docs to write when settled:
architecture.md, duck-core.md, duck-protocol.md.

## Tools and gotchas

The generic board tools moved to ~/Electronics/pcbkit (own git repo,
2026-10-09): `pcbkit <tool> ...`, run from the project root; settings for
this board are in pcbkit.toml (stackup, net classes, connector legends,
KRT paths and nets, U1 pad 29 exception). pcbkit README has the pipeline.
Only the board-specific placement scripts stay here: tools/place.py,
tools/compact.py.

- `pcbkit mkboard <netlist.xml> <project_dir> <out.kicad_pcb>`:
  builds a fresh board from a KiCad XML netlist (footprints linked by
  symbol UUID, nets assigned, parked in a grid). Only for an unplaced
  board: it discards placement. Write `out` to a scratch directory and
  copy only the .kicad_pcb back: pcbnew's Save rewrites the
  .kicad_pro next to the board and strips schematic settings and net
  class patterns.
- `pcbkit setrules <pcb> <pro>`: applies the stackup, board rules
  and net class values. Run after mkboard.
- `pcbkit outline <in.pcb> <out.pcb> [L] [H]`: Edge.Cuts rectangle
  (default 180 x 40 mm, board uses 250 x 50, 1 mm corner radius) plus H1-H4 M3 NPTH holes
  4 mm in from each corner, board-only. Idempotent; re-run after
  mkboard (which parks parts at x < 0, left of the outline). Same
  scratch-dir rule as mkboard. Order: mkboard -> outline -> place -> silk -> setrules -> krt_route -> gndpour.
- `tools/place.py <in.pcb> <out.pcb>`: first grouped placement for the
  230 x 40 strip (zones along x: power 0-28, Ethernet 28-60, MCU/USB
  60-100, probes + J8/J9/J10 100-130, U14/U15/U16/U17 130-160, node
  channels 160-220 in 4 columns, ch1-4 top row, ch5-8 bottom row). RJ45
  and USB-C openings on the top edge, WROOM antenna overhanging the
  bottom edge. Anchors big parts, packs the rest per sheet. A start for
  hand placement only: re-running it discards hand moves.
- `pcbkit silk <in.pcb> <out.pcb>`: values to F.Fab, silk refs hidden
  on small passives (F.Fab keeps them), other refs 0.8 mm placed clear
  of pads, silk outlines, other courtyards and each other (connectors
  first). Run after place. Only expected silk DRC hits: U1's outline
  where the antenna overhangs the bottom edge.
- `pcbkit krt-route`: routes with KiCadRoutingTools (drandyhaas; checkout
  and venv in ~/Electronics/krt, pcbkit's default; rebuild the Rust core with
  CARGO_TARGET_DIR unset). Strips old copper, then planes (GND In1, +3V3
  In2), Ethernet and USB pairs, then everything on F.Cu/B.Cu only. Runs on
  a copy in ~/.cache/granite-pcb/route because KRT rewrites the .kicad_pro
  next to the board; only the .kicad_pcb comes back. Keeps hand placement.
  Grade with kicad-cli DRC, never with KRT's own checks.
- `pcbkit gndpour <in.pcb> <out.pcb>`: GND pours on F.Cu/B.Cu (1 mm short
  of the short edges for the rails) and
  0.6/0.3 stitching vias (group "gnd-stitch", re-runnable). Run after
  routing.
- `tools/compact.py <in> <out>`: the 199 mm re-placement of the region
  right of the MCU block (deletes its copper, places, moves the right edge,
  H2/H3, pours and keep-outs, lays the GND straps and escape vias KRT
  cannot find). Then silk.py, connlabels.py, refill, `KRT_EXTRA="--ordering
  mps" pcbkit krt-reroute --keep "*"`, then targeted passes on what is open.
- `pcbkit viaout <in> <out>`: moves vias out of SMD pads (KRT's plane
  welds) where a clear spot exists. KRT runs now pass
  --same-net-pad-clearance 0.15, which avoids most of them; check with a
  via-in-pad count after every KRT run.
- Prune (`pcbkit prune`) only when DRC shows 0 unconnected: on an open
  route both halves count as dangling and prune eats them.
- After KRT: delete any tracks on In1/In2 (redundant, they cut the 3V3
  plane) and any vias KRT adds inside U1 pad 29 beyond the 4 thermal ones.
- `pcbkit krt-reroute [--keep] NET...`: targeted pass after moving a few parts.
  Deletes all copper of the named nets, reroutes them on F.Cu/B.Cu, runs a
  GND pass without rip, refills zones via kicad-cli and copies the board
  back. Name every non-GND net on the moved parts plus the open nets.
  Does not clean GND stubs left at old pad positions.
- `pcbkit jlcfab [pcb] [out]` (KiCad python): JLC outputs into fab/
  (gitignored): Gerbers + Excellon zip, BOM (Comment/Designator/Footprint/
  LCSC Part #, grouped by LCSC), CPL (absolute mm, Y flipped like the
  Gerbers, THT parts at pad centre), and a list of rotation-corrected parts
  (subset of matthewlai/JLCKicadTools' table) to check in JLC's preview.
  Skips DNP (J8) and parts without LCSC (H1-H4, TP1-TP4).
- `pcbkit connlabels <in.pcb> <out.pcb>`: connector function labels on
  F.Silkscreen ("J11 NODE 1", "J3 19V IN", ...) plus a pin legend under
  the wire-to-board connectors (node: PW RS CM L+ L-; 19 V: + -; 1-wire:
  3V DQ G; I2C: G 3V DA CL; dry in: 1 2 3 4 G). Hides those silk refs
  (F.Fab keeps them), places around existing silk and pads, group
  "conn-labels". Run after silk.py, which would show the refs again.
- `pcbkit/pcbtool.py`: helpers for scripted hand routing (add tracks and
  vias at exact coordinates, delete a net's copper in a region) and
  render(): a region PNG with F.Cu red, B.Cu blue, highlighted nets and
  DRC opens/violations drawn in. `pcbkit prune <pcb> <drc.rpt>` deletes
  what DRC flags as dangling; repeat DRC + prune until clean.
- `pcbkit handroute <pcb> <plan.py> [--save]` (added 2026-10-22, the
  loop that closed the pm-19v-200w opens): a plan of ('delseg', net,
  layer, (x0,y0,x1,y1)) / ('delvia', ...) / ('delreg', ...) / ('trk',
  net, layer, [pts], w) / ('via', net, (x,y), size, drill) applied to a
  copy in ~/.cache/pcbkit/<board>/handroute, zones refilled, kicad-cli
  DRC, region issues listed; H/V/45 enforced on tracks. `pcbkit view
  <pcb> <png> x0 y0 x1 y1 [NET...]` draws every copper layer (In1
  green, zone fills, labelled vias) for reading a spot before planning.
  Working method: dump the region's pads/tracks/vias with pcbtool, draw
  it with view, write the plan with explicit coordinates, run handroute
  until the region is clean, then --save.
- Board state 2026-10-08 (afternoon, superseded): placement by place.py + the user's
  hand moves (whole board shifted +25/+28.6 mm on the sheet, MCU-corner
  parts moved), routed by krt_route.sh, poured by gndpour.py, targeted KRT
  passes on the open nets. J8 area spread: RN1 (132, 68.5) and RN2
  (132, 73) rot 180 between U1 and J8, U7 (146.3, 69) beside J8 pins 9-11,
  U18 (151.3, 68.5) above J10. U7/U18 centre GND pads 3+8 strapped on F.Cu
  to a 0.6/0.3 GND via 1.2 mm right of pad 8 (KRT cannot reach them). 22
  nets rerouted (all J8/RN/DRYC/EXP nets incl. EXP_nRESET_INT, which ran
  through the RN1 spot, plus the W5500 SPI and ETH_LED_ACT).
- Board state 2026-10-08 (evening): FULLY ROUTED, first pass. DRC
  (refill zones first: KRT does not refill, a stale fill shows as
  hundreds of fake clearance errors): 0 unconnected, 0 parity, 4
  violations: 2 silk (antenna overhang, intended), 2 starved thermals on
  J8 GND pins 3/4 (THT, also tied to the In1 plane). ERC 0. Hand work
  (scripted through tools/pcbtool.py, geometry in the commit messages):
  - Ethernet MDI: J1 -> R20/R21, C28/C29, R22/R23 -> 33R row straight;
    TX/RX crossovers between the 33R row and U3 on 0.5/0.2 vias (N line
    on B.Cu). W5500 AVDD pins 4-8 and 11-15 joined under the LQFP body,
    GND pins 9/19 to inner plane vias, EXRES straight to R15.
  - Crystal: XO on F.Cu around Y2's right, XI under Y2 on B.Cu.
  - SPI/INT/RST: the W5500 edge order (CS SCLK MISO MOSI INT RST) is the
    reverse of the ESP32 west column (CS SCLK MOSI MISO INT RST), so each
    line runs east on F.Cu at its own 0.8 mm level and transposes on its
    own B.Cu column at x 96-100; RST stays on F.Cu. Pull-ups R16/R17/R18
    moved into the bundle (x 80-86) with +3V3 plane vias.
  - GPIO_IO15 to RN2 under the module on B.Cu (clear of the U1 thermal
    pad), GPIO_IO8 over to a via beside RN1; C6_EN, EXP_nRESET,
    I2C_EXT_SCL/SDA, HDR_IO15 rerouted by KRT around them.
  - USB: R34/R35 moved next to U1 pins 13/14, U4 -> R34/R35 routed as a
    0.25/0.15 pair (KRT route_diff); connector side unchanged (D+/D- pad
    joins under the receptacle, normal for USB-C).
  - Power section re-placed for tight loops (the old one had U8's input
    caps ~17 mm and its bootstrap cap ~20 mm away): U8 at (47.5, 62) with
    L3 0.7 mm off SW, C42/C41/C40 on a VIN bar under pin 3, GND via under
    the body, EN tied to VIN under the body, C43 above, R37/R38 at FB;
    C44/C45 and D2 at L3's output. U2 at (32, 59) with L1 at SW, C3 under
    VIN, C4 at the output, EN tied to VIN under the body. Input chain
    J3 -> F3 -> D8 with D1 below. C51 moved left of its old spot.
  - The rest of the board is KRT. KRT put many F.Cu tracks under the ESP32
    module body (see next steps).
  - Later the same day: connector function labels + pin legends on the
    silk (tools/connlabels.py); R15 swapped to C11692 (stock); 3D models
    for K1-K16, U16/U17, J1, U1 in 3dmodels/ (see its README); JLC
    outputs via tools/jlcfab.py. All LCSC parts were in stock for 8
    boards on 2026-10-08 (jlcsearch); 27 Basic / 33 Extended.
- Board state 2026-10-08 (night): review fix pass (docs/review-2026-10.md
  "Status"). New parts R65/C52 (VBUS bleeder, left of J2), D9 (BUCK_5V
  crowbar, below D2). Rule areas: 6.5 mm F/B.Cu keep-outs at H1-H4 and
  "U1 body: no F.Cu tracks"; DRU rules for hole clearance 0.3 mm and
  non-GND vias 0.5 mm from U1 pad 29. Zones end 1 mm from the short
  edges. Autorouter vias moved out of SMD pads (only the U1 pad 29
  thermal vias stay in a pad). tools/silk.py and tools/connlabels.py
  now write 1.0/0.15 mm text and widen footprint silk to 0.15 mm.
- Check after any change: `kicad-cli sch erc --severity-all`,
  `kicad-cli pcb drc --schematic-parity`. Expect 0 parity issues.
- kicad-cli occasionally re-serializes granite_controller.kicad_pro;
  `git diff` it and restore with `git checkout` if it changed.
- Do not use the KiCad MCP schematic tools on these files: they
  reformat whole sheets. Edit s-expressions as text.
- If KiCad has the project open, it can overwrite files edited on
  disk; ask the user to close or reload.
- Commits are GPG-signed; the pinentry times out when the user is
  away. Retry when they are back; never bypass signing.
- The original schematic generator scripts lived in a session
  scratchpad and are gone; the sheets are hand-editable now.
