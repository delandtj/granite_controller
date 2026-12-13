# Handoff - granite-plane (updated 2026-12-13)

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

Older sessions (before 2026-12-08) are in docs/handoff-archive.md.

## Open items carried over (details in docs/handoff-archive.md)

Not re-checked on 2026-12-10; some may be stale. The section in the
archive where each one is described is in parentheses.

Bench and firmware
- TCA6424A expanders reset mid-run, cause unknown; the watcher
  (a57f5fc) catches and undoes it. Next: scope a unit's 3V3 and
  expander RESET, wiggle-test the chain connectors. Next unit rev
  candidate: 100 nF on each expander /RESET. (2026-12-02, 2026-11-30)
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
- G0B1CCT6 for the second order: LCSC stock, pcbkit variant, ADR 0002
  flash layout for 256 KB, plane-boot then link updates. G070 cores
  stay on SWD (image ~54 KB, over the 52 KB slot). (2026-11-25)
- core-fd next rev: DNP SWD header, USART2 and BOOT0 / NRST test pads.
  (2026-11-25: core-fd next rev)
- PM boards next rev: COILANK land for the coil. (2026-11-23)
- Batch 1 boards: decide the slot-FET rework. Pod: protection outside
  the fluid, frames checked before filling. (2026-11-12)
- Controller power from the first core: its isolated 12 V is designed
  for ~100 mA, the controller needs ~0.2 A. (2026-11-29)

Infra
- RB5009 metal provider blocked on the admin password; resume from
  docs/integration-metal-provider-handoff.md. (2026-12-08 remote,
  below)
- Workstation lacks clang21 (clean granite-fw build fails). (2026-12-08
  remote, below)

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

