# Granite controller firmware

Rust on ESP-IDF for the Granite controller: an ESP32-C6-WROOM-1-N8
(RISC-V, 8 MB flash) with a WIZnet W5500 on SPI2, a plane link to up to
8 power planes, DS18B20 probes, a TMP1075, a VIN divider, four
dry-contact inputs and an external I2C bus on J8/J9.

**A node is a slot on a plane**, not a pair of buttons on the
controller. Node id = `8 * (plane address - 0x30) + slot + 1`, so 1-64.
The rev C node section (two MCP23017 expanders, 16 photoMOS relays, the
press engine, the LED sense) is gone from this firmware with ADR 0004
decision 1: the plane owns the rail, the buttons, the LED and the
sequencing, and the controller sends it verbs over the link.

The board in hand is **controller-fd**, whose plane link is a CAN FD bus
(an MCP2518FD on the W5500's SPI bus); the rev D board, with an isolated
I2C link, was never built.

Where the reasoning and the detail live:

| What | Where |
|---|---|
| Controller firmware architecture | `docs/adr/0001-firmware-architecture.md` |
| Plane firmware core | `docs/adr/0002-plane-core-firmware.md` |
| Plane link protocol (frames, blocks, tags) | `docs/adr/0003-plane-link-protocol.md` |
| Nodes on planes: the model and the verbs | `docs/adr/0004-controller-rev-d-node-model.md` |
| CAN FD transport under that protocol | `docs/adr/0005-plane-link-can-fd-transport.md` |
| The block switch | `docs/adr/0006-block-switch.md` |
| The crash record | `docs/adr/0007-crash-record.md` |
| MQTT: topics, verbs, recipes (operator guide) | `docs/mqtt.md` |
| The block switch (operator guide) | `docs/switch.md` |
| Modbus register map (generated) | `docs/modbus_map.md` |
| Home Assistant | `docs/home-assistant.md` |
| Hardware and pin map | `../docs/controller.md` (rev C base), `../docs/controller-rev-d.md` (the delta), hardware ADR `../docs/adr/0006-plane-link-can-fd.md` for the FD generation |
| Installer and operator book | `../site/` (`mdbook serve site`) |

This file is authoritative for the toolchain, the cargo features, the
build and flash commands and the layout. Where it would otherwise copy
an operator guide or an ADR, it summarises and points.

## What is in the image today

Everything from the hardware layer up is built and runs: the two I2C
buses, the CAN FD plane link, the probes, the board temperature, VIN and
the status LED; the platform layer (NVS config, identity and recovery,
W5500 networking with commit-confirm, SNTP, mDNS, USB console, OTA with
probation, a 16 KB log ring, the crash record); the plane client, the
actuator jobs, the rule engine and the dispatcher from `granite-core`;
and all three northbound interfaces - the HTTPS setup page plus
`/api/v1`, an MQTT client, and a Modbus TCP server. MQTT and Modbus are
off in the default configuration.

Hardware status, 2026-11-29:

- A controller-fd board is on the bench and has been driving a plane
  core over CAN FD since 2026-11-25: discovery, slot telemetry, the node
  verbs, the intended-off set, boot policy, plane events and the plane
  log ring. OTA pulls have been installed and marked `valid`.
- One plane on the bus so far, and `plane_update` has no effect in
  practice: the G070 core image (~54 KB) is over ADR 0002's 52 KB ACTIVE
  slot, so cores are flashed over SWD.
- The **rev D** (isolated I2C) link is a stub: every address NAKs
  (`src/hw/plane_link.rs`), because no rev D board exists. The rev C
  bench board still has an image (`rev-c`), which is the same pin map.
- The **four dry inputs are unwired** (`hw::dry::DryGpio::unwired`):
  ADR 0004 decision 9 leaves their GPIOs to a hardware spec that does
  not exist, so every read answers `not_present` and the snapshot keeps
  `dry_in: null` rather than four plausible open contacts.
- Not verified on hardware: an image built with
  `sdkconfig.defaults.signing` accepting a signed image over OTA.

## Crate layout

```
firmware/
  Cargo.toml          workspace: granite-core, granite-proto,
                      granite-sim, mcp2518fd, plane-logic
  granite-core/       no ESP-IDF, host-tested: hal traits, the plane
                      client, node settings, boot policy, rules,
                      config, messages, the crash record, dispatcher,
                      the HTTP API handlers, the Modbus frame handler
                      and register map, the block switch's model,
                      parsers, forms and planner
  granite-proto/      the plane link wire format (no_std, no alloc, no
                      dependencies): frames, TLV records, CRC-8, the
                      CAN FD identifiers and segmentation. Shared by
                      the controller, the plane and the simulator
  plane-logic/        the plane firmware core (no_std, no alloc): the
                      plane model, discovery, the poll schedule, the
                      sequencer, the unit drivers, the latches, the
                      link, the update and log rings. Builds for
                      thumbv6m, and with the `sim` feature on the host
  mcp2518fd/          MCP2518FD driver, used by the controller's
                      link-canfd image and by plane-fd
  granite-fw/         the ESP-IDF binary for the controller. A
                      standalone cargo crate, deliberately NOT a
                      workspace member: its own target, toolchain and
                      linker
    src/hw/           hardware layer: the plane link (CAN FD or the
                      I2C stub), dry inputs, probes, TMP1075, VIN, LED,
                      both I2C buses, the devboard RGB mirror
    src/platform/     NVS store, identity, net, console, OTA, log ring,
                      the crash record and coredump glue, mem (the
                      heavy-operation gate), the API trait
                      implementations, wifi_dev
    src/http.rs       HTTPS server and the API glue
    src/mqtt.rs       the broker session
    src/modbus.rs     the Modbus TCP listener
    src/switch/       the block switch: the HTTP client and the worker
                      thread (the model, parsers, form builders and
                      planner are host-tested in granite-core/src/switch)
    src/main.rs       boot order and the integration of all of it
    components/       one local ESP-IDF component, granite_lwip (see
                      "Network behaviour")
  plane-fd/           the plane core binary (STM32G070 / G0B1, embassy,
                      thumbv6m). Excluded from the workspace for the
                      same reason as granite-fw; see plane-fd/README.md
  granite-sim/        host binary: granite-core over fake hardware and
                      fake planes that run the real plane-logic, with
                      the real setup page
  web/                the setup page (plain HTML/CSS/JS, gzipped into
                      the image by build.sh)
  docs/adr/           architecture decisions
  docs/modbus_map.md  generated from granite-core
```

The rev D (I2C link) plane binary `plane-fw` is frozen in
`attic/firmware/plane-fw`.

Every component in `granite-core`, `granite-proto` and `plane-logic` is
host-tested (`cargo test` in `firmware/`); `granite-fw` is glue and is
tested on hardware.

## Versions

| Component | Version |
|---|---|
| esp-idf-svc | 0.53.0 |
| esp-idf-hal | 0.47.0 |
| esp-idf-sys | 0.38.1 |
| embuild (build dep) | 0.33.5 |
| ESP-IDF | v5.5.5 (the default of esp-idf-sys 0.38.1, pinned in `granite-fw/.cargo/config.toml`) |
| Rust | nightly-2026-10-08 with `build-std` (pinned in `granite-fw/rust-toolchain.toml`, see "Toolchain install") |
| libclang (bindgen) | 21 (not 23, see "Toolchain install") |
| Target | `riscv32imac-esp-espidf` |

The ESP32-C6 is RISC-V, so the build uses upstream **nightly** plus
`build-std`, not the Xtensa-only `esp` toolchain from espup.

Two ESP-IDF managed components are pulled in from
`granite-fw/Cargo.toml`: `espressif/onewire_bus` (the RMT-based 1-wire
driver the DS18B20 code sits on) and `espressif/mdns`. One component is
local: `granite-fw/components/granite_lwip`.

## Toolchain install

```sh
# The pinned nightly with the standard library sources (build-std).
# rustup also installs it on the first cargo call in granite-fw/.
rustup toolchain install nightly-2026-10-08 --profile minimal -c rust-src -c clippy

# Linker wrapper and flash tool.
cargo install ldproxy espflash     # or use your distribution's packages
# Arch: pacman -S ldproxy espflash

# Native build tools the ESP-IDF CMake build needs.
#   cmake, ninja, python3, git
# Arch: pacman -S cmake ninja python git

# libclang 21 for bindgen, when the system clang is 23 (Arch: clang21).
export LIBCLANG_PATH=/usr/lib/llvm21/lib
```

Two pins, both found on 2026-11-23 on a fresh machine:

- **Nightly is pinned to nightly-2026-10-08.** Later ones do not build:
  - from nightly-2026-10-17 std pins libc 0.2.191 (rust-lang/rust
    b728431fc, 2026-10-16). Its newlib `stat` has `st_atim` /
    `st_mtim` / `st_ctim`, std's espidf code still reads `st_atime` /
    `st_mtime` / `st_ctime`, so `std` itself fails to compile under
    build-std (`no field st_mtime on type libc::stat`).
  - nightly-2026-10-16 (still libc 0.2.189) panics in rustc on
    esp-idf-svc 0.53.0's `wifi.rs` (`compare_impl_item`, `scan_n`).

  To move the pin, try the new nightly with a full
  `cargo +nightly-YYYY-MM-DD build --release` first; the std error shows
  up within seconds, the rustc panic only at esp-idf-svc.
- **libclang 23 breaks the esp-idf-sys bindings.** With clang 23.1.5 as
  the system libclang, bindgen emits newlib's `struct _reent` as an
  opaque `{ _address: u8 }` and esp-idf-sys 0.38.1 fails in `stdio.rs`
  (`no field _stdin on type _reent`). libclang 21 generates the full
  struct. bindgen takes the newest `libclang.so` it finds unless
  `LIBCLANG_PATH` points elsewhere. esp-idf-sys sets `LIBCLANG_PATH` by
  itself only when `espup` has left its libclang symlink (a machine
  with the Xtensa toolchain installed); the esp-clang that ESP-IDF
  downloads into `.embuild/` ships without libclang. After changing
  `LIBCLANG_PATH`, the bindings regenerate on the next build (bindgen's
  build script reruns on it, esp-idf-sys follows).

The ESP-IDF checkout and its toolchains are downloaded on the first
build by `esp-idf-sys` into `granite-fw/.embuild/espressif/` (sources
under `.embuild/espressif/esp-idf/v5.5.5`; with
`ESP_IDF_TOOLS_INSTALL_DIR=global` they go to `~/.espressif` instead).
Nothing of that lands in the repo; `.embuild/` and `target/` are
gitignored. The first build takes a while (ESP-IDF download plus a full
ESP-IDF compile); later builds are quick.

## Build

```sh
cd firmware/granite-fw
cargo build --release                 # the FD image: link-canfd
cargo clippy --release --all-targets -- -D warnings
```

The host crates build and test normally:

```sh
cd firmware
cargo test                     # granite-core, granite-proto,
                               # plane-logic, mcp2518fd, granite-sim
```

### One link per image

Hardware ADR 0006 (`../docs/adr/0006-plane-link-can-fd.md`,
architecture component 7) gives each image exactly one plane link,
picked by a cargo feature. Exactly one of the two must be set and
`src/lib.rs` refuses the build with a `compile_error!` otherwise - both
set or neither set is a mistake, never a default.

| feature | board | link |
|---|---|---|
| `link-canfd` (**default**) | controller-fd | MCP2518FD on the W5500's SPI bus, the CAN FD transport of firmware ADR 0005 |
| `link-i2c` | rev D | isolated I2C on GPIO2 / GPIO3, EXP_INT GPIO0; still the NAK stub |

```sh
cargo build --release                                            # canfd
cargo build --release --no-default-features --features link-i2c  # rev D
cargo build --release --no-default-features \
    --features link-i2c,devboard                                 # rev D on a devkit
```

The feature decides what three pins are, because the two boards wire
them differently (`src/hw/mod.rs`, "The two links, and the pins they
take"):

| pin | `link-i2c` | `link-canfd` |
|---|---|---|
| GPIO0 | EXP_INT (planes' wired-OR interrupt) | TCAN1044V STB, driven low for normal mode |
| GPIO2 | plane link SDA (HP I2C) | MCP2518FD nCS |
| GPIO3 | plane link SCL (HP I2C) | MCP2518FD nINT |
| GPIO6 / 7 | local I2C (LP): J9 | local I2C (LP): J9 **and the TMP1075** |

controller-fd has no HP I2C bus at all - its TMP1075 sits on the local
bus with J9 - so the FD build never opens `I2C_NUM_0` and reads the
board temperature over LP I2C. The MCP2518FD is a second device on the
W5500's bus (`platform::net::spi_bus` builds the bus before either
device): its own chip select, its own 10 MHz clock, below the ~17 MHz
erratum ceiling at a 40 MHz SYSCLK; the W5500 keeps its 20 MHz.

### The features in full

Link and board:

- `link-canfd`, `link-i2c`: above, exactly one.
- `rev-c`: the rev C bench board. Rev C has the `link-i2c` pin map
  (TMP1075 U5 and the U14 / U15 expanders on GPIO2 / GPIO3, EXP_INT on
  GPIO0) and no MCP2518FD, so this is an alias for `link-i2c`; the
  board temperature reads and the image confirms itself without
  `link-bench`. Build it with
  `cargo build --release --no-default-features --features rev-c`.
- `link-bench`: a link that does not come up is logged instead of
  keeping the image from confirming itself (see "probation" below). For
  an FD image on a board with no MCP2518FD on it (a devkit, or the rev C
  bench board before `rev-c`). Included in `devboard`. An FD image on
  rev C cannot read the TMP1075, which it looks for on GPIO6 / GPIO7.
  **Never in a shipped image.**

Devboard (see "Testing on a devboard"): `hwtest`, `wifi-dev`,
`rgb-led`, and `devboard` = `wifi-dev` + `rgb-led` + `link-bench`.

Bench fault injection, each one breaking the board on purpose and none
of them in a shipped image:

- `boot-hang-test`: hang at boot while on probation, so only the RTC
  watchdog can recover the board.
- `dispatcher-hang-test`: hang the dispatcher on a `probe_scan`
  command, so the task watchdog has to reset the board.
- `crash-test`: adds the console commands `crash test-panic` and
  `crash test-wdt` (ADR 0007 "Verification"). Both were used on the
  bench on 2026-11-29 to check the crash record.

`granite-fw/Cargo.toml` still declares `deadline-test`, which stalled a
photoMOS release so the `esp_timer` press deadline had to open the
relay. Nothing is compiled under it any more: the relays went with the
rev C node section and `src/hw/relays.rs` does not exist.

`link` on the console prints the link kind and, on an FD build, the
transport's counters: frames in and out and blocked sends, message
reads / writes / timeouts / events, the discovery scan (`scan probes N
unanswered N (empty addresses, normal)` - an address with no plane
answers nothing, which is how absence reads), dropped frames by reason,
reassembly drops by reason, and TEC / REC with the bus-off count (ADR
0005 decision 8). `status` carries one summary line.

`MCU=esp32c6`, `ESP_IDF_VERSION=v5.5.5` and `CARGO_WORKSPACE_DIR` come
from `.cargo/config.toml`, so no environment setup is needed. The last
one matters: `esp-idf-sys` looks for `sdkconfig.defaults` relative to
the cargo workspace directory, which embuild derives from the target
directory - with a `CARGO_TARGET_DIR` pointing outside the crate that
guess lands in the wrong place and the configuration is silently
ignored. Do not set `CARGO_TARGET_DIR` for this repo.

The build output is `target/riscv32imac-esp-espidf/release/granite-fw`
(an ELF; espflash turns it into an image while flashing).

### Image size

Release, default features (`link-canfd`), measured 2026-11-29:
**1,978,496 bytes of the 3,997,696-byte slot, 49.5 %**. For the trend:
1,868,800 bytes (46.7 %) on 2026-11-12, before the plane log readout,
the second block switch and the crash record; 1,706,432 on 2026-11-06,
before the block switch, which cost +160 KB where ADR 0006 guessed
30-80 KB; 1,654,816 on 2026-11-04, before the CAN transport and
`mcp251xfd` (+52 KB).

`cargo build --release` keeps `opt-level = "s"` and `lto = true`; do not
switch the release profile to `3` without checking that number again.
The number comes from

```sh
espflash save-image --chip esp32c6 --flash-size 8mb \
    --partition-table partitions.csv \
    target/riscv32imac-esp-espidf/release/granite-fw /tmp/granite-fw.bin
```

which prints `App/part. size` and the percentage.

## Flash and monitor

The USB-C connector is the ESP32-C6's **USB Serial/JTAG** peripheral,
and the console is on it (`CONFIG_ESP_CONSOLE_USB_SERIAL_JTAG=y`);
UART0 is left to the 1-wire probe bus. It usually shows up as
`/dev/ttyACM0`. Note that a host opening that port resets the C6: the
reset reason is then `external` and no crash record is written.

```sh
cd firmware/granite-fw
espflash flash --monitor --port /dev/ttyACM0 \
    --bootloader target/riscv32imac-esp-espidf/release/build/bootloader.bin \
    --partition-table partitions.csv \
    --target-app-partition ota_0 \
    --erase-parts otadata \
    target/riscv32imac-esp-espidf/release/granite-fw
# monitor only (the --elf gives symbol names in a panic backtrace):
espflash monitor --port /dev/ttyACM0 \
    --elf target/riscv32imac-esp-espidf/release/granite-fw
```

That is the whole bench flash: one invocation, no second pass. All four
extra flags matter.

- Without `--bootloader`, espflash flashes the bootloader it bundles
  itself (an ESP-IDF v6.1-beta build at espflash 4.6.0) instead of the
  one the ESP-IDF build produced from `sdkconfig.defaults`, so
  `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE` and the signature check would
  not be the ones in the bootloader on the chip.
- Without `--partition-table`, the default single-app table is flashed
  and there are no OTA slots.
- `--target-app-partition ota_0` is required: there is no `factory`
  partition, so with no label espflash has no default app slot to write.
- `--erase-parts otadata` makes the bootloader pick `ota_0` on the next
  boot. On a board with OTA history (old layout or new), `otadata`
  holds a sequence number that can select `ota_1`, so the bootloader
  would otherwise boot that stale slot, not the image just flashed.

`nvs` is never written by `espflash flash` and it sits at the same
offset in the old and the new table, so the configuration, the device
key and certificate and the recovery token survive a reflash - including
the reflash that moves an existing bench board from the old layout to
this one. Erase NVS on purpose with `espflash erase-parts nvs` or with
the console's `factory-reset CONFIRM` (which keeps the `factory`
namespace: the recovery token, the fleet key and the device key and
certificate - an NVS namespace that happens to share the name of the
dropped partition and has nothing to do with it).

If the board does not enter download mode by itself, pull the BOOT test
pad (GPIO9) to GND while powering up.

## Partition layout

`granite-fw/partitions.csv`, 8 MB flash, table at 0x8000:

| Name | Type | SubType | Offset | Size |
|---|---|---|---|---|
| nvs | data | nvs | 0x9000 | 192 K |
| otadata | data | ota | 0x39000 | 8 K |
| coredump | data | coredump | 0x3B000 | 64 K |
| ota_0 | app | ota_0 | 0x50000 | 0x3D0000 (3,997,696 B) |
| ota_1 | app | ota_1 | 0x420000 | 0x3D0000 (3,997,696 B) |

Last byte used is 0x7F0000, so 64 K of the 8 MB stays free. App
partitions need 64 K alignment, which leaves a 20 K hole between
`coredump` (ends 0x4B000) and `ota_0` (starts 0x50000).

There is no `factory` partition (user decision, 2026-11-04): its 2.5 MB
went to the two OTA slots instead. With bootloader app rollback an
update never overwrites the slot it is running from, so one OTA slot
always holds the last image that passed self-validation and two bad
updates in a row cannot brick the board. `factory` only covered both
OTA images being invalid at the same time, and it did not help with an
image that validates but is subtly broken. The cost: if both OTA slots
are invalid the board needs USB.

The bench image goes to `ota_0` (see the flash command above); OTA then
alternates `ota_0`/`ota_1`.

`esp-idf-sys` cannot hand the ESP-IDF build a partition CSV that lives
outside its own generated project directory (its README, "Known
limitations", says not to set `CONFIG_PARTITION_TABLE_CUSTOM` at all),
so the table is applied **at flash time**: always pass
`--partition-table partitions.csv` to `espflash`. `sdkconfig.defaults`
selects the large single-app table instead, purely so the build-time
image size check has 1.5 MB of headroom; that choice never reaches the
chip.

## Boot order

`main.rs` fixes it and the comments there say why no line may move:

1. `link_patches`, the panic hook that keeps a panic message for the
   next boot (ADR 0007), and the RTC watchdog handling for an image on
   probation.
2. The log ring in front of the ESP-IDF logger, so the first boot lines
   are already in `log tail`.
3. GPIO10 and GPIO4, the rev C expander reset lines, are **parked as
   inputs** with their pull-downs. There is no expander to hold in
   reset any more (ADR 0004 decision 1), and nothing this firmware
   drives can move a node by itself; parking the two pins leaves a rev C
   board's relays open under a rev D image and leaves neither pin
   floating.
4. Shared state (the `Observed` snapshot, the command channel, the
   event bus, the fault word) and then the platform layer: NVS, config,
   identity (recovery token and device certificate on a first boot),
   OTA state and probation, the network thread.
5. Hardware layer. A layer that does not come up is logged, not fatal:
   the console and the network must stay reachable on a board whose I2C
   bus is dead, and the dispatcher then runs with no plane link, which
   refuses every node command honestly.
6. Console, dispatcher thread, sense thread, LED thread.
7. HTTPS and `/api/v1`, the MQTT worker, the Modbus supervisor, the
   switch worker, the config watcher.
8. One `boot complete: heap ...` line, then the 10 s heartbeat,
   with one per-task stack census 120 s in.

## First boot

On a board with an empty `nvs` the firmware

1. writes the default configuration (DHCP, MQTT off, Modbus off, both
   block switches off, boot policy `leave`, log level `warn`, the three
   example rules present and disabled),
2. generates the per-device recovery token (20 random bytes, base32,
   grouped) into the `factory` namespace and prints it **once**,
3. generates the HTTPS device certificate (ECDSA P-256, self-signed,
   CN = the device id, `notBefore` = the firmware build time, 10 years)
   with mbedTLS and prints its SHA-256 fingerprint.

Both are reloaded on every later boot; the token is printed again by the
`recovery-token` console command, the fingerprint by `id`. The device
key and certificate live in the `factory` namespace next to the recovery
token, so a factory reset keeps the fingerprint and anything pinning it
keeps working. A factory reset does clear the "recovery token already
shown" flag, so the first setup after a reset shows the token again (it
is the same token).

The identity is the eFuse MAC: device id, hostname, mDNS name and the
default MQTT client id are all `granite-<last 6 hex of the Ethernet
MAC>`. **Write the MAC and the recovery token down together before the
board is sealed** - that pair is the whole recovery path for a submerged
controller.

Then, from a browser on the same network:

1. `http://granite-xxxxxx.local/id` or `https://<ip>/id` (both
   unauthenticated, read only) confirms which board you are talking to
   and prints the certificate fingerprint to compare against the console.
2. The page refuses everything until the admin password is set - there
   is no default password. Set it on the first-setup page, or over USB
   with `set-password <pw>`.
3. The Security page shows the recovery token once. The same page takes
   the fleet recovery public key.

An optional fleet recovery public key (ECDSA P-256, PEM) can be baked
into the image:

```sh
FLEET_RECOVERY_PUBKEY="$(cat fleet-recovery.pub)" cargo build --release
```

A freshly flashed board then already trusts it; otherwise it is set at
commissioning. The private key never touches a board; `granite-sim
recover` is the host tool that uses it.

## Console

The USB-C connector carries an interactive console
(`CONFIG_ESP_CONSOLE_USB_SERIAL_JTAG=y`, driven through the
`usb_serial_jtag` driver rather than through `stdin`). Physical access
is full access; the console asks for no password and is not a network
path.

```
granite> help
  id                    device id, mac, firmware, cert fingerprint
  status                net, ota slot and state, uptime, free heap
  net                   network detail
  set-password <pw>     set the admin password (first setup or reset)
  recovery-token        print the per-device recovery token again
  fleet-key             fleet recovery key fingerprint
  factory-reset CONFIRM erase config and secrets, keep factory, reboot
  ota-mark-valid        confirm the running image
  reboot                restart through the planned-reboot path
  crash                 the crash record: why the last unplanned restart
  crash ack             mark it seen (clears the page banner, fault 10)
  crash clear           zero the counter and drop the record
  log [n]               last n lines of the log ring (default 40)
  stacks                per-task stack headroom, worst first
  link                  plane link: kind, frames, errors, bus state
  i2c scan              addresses answering on the external bus (J8/J9)
  i2c read <a> <n>      read n bytes from address a
  i2c rreg <a> <r> <n>  write register r, read n bytes back
  i2c write <a> <b>...  write bytes (a register write is <r> <value>...)
                        numbers are hex with 0x or decimal
  help                  this list
```

A `crash-test` build adds `crash test-panic` and `crash test-wdt`.

`i2c` is a bench tool for add-on boards on the external bus (GPIO6 /
GPIO7, J8 and J9). It talks to the bus directly, beside the hardware
layer, so it can drive anything on it - including, later, devices a
driver owns. For example, a PCA9535 relay board at 0x20: `i2c rreg 0x20
6 2` reads the config registers (`ff ff` after power-up), `i2c write
0x20 2 0xff` then `i2c write 0x20 6 0x00` makes port 0 outputs, all
high.

`stacks` lists every FreeRTOS task with its stack high-water mark in
bytes (ESP-IDF reports bytes, not the words upstream FreeRTOS
documents), least headroom first, plus the size and the percentage used
where the size is known - the threads the firmware spawns through
`platform::spawn` and the ESP-IDF main task. The same block is logged
once at info level 120 s after boot. It needs
`CONFIG_FREERTOS_USE_TRACE_FACILITY=y`, and it is how to check a stack
budget under `lto = true`: LTO inlines large constructors into caller
frames, which is what overflowed the dispatcher's old 12 KB stack.

`espflash monitor` does not forward keystrokes in non-interactive mode;
use it interactively, or any serial terminal (`picocom /dev/ttyACM0`).

## Nodes, planes and the verbs

The model is ADR 0004; `granite-core/src/plane/` is the implementation
and `docs/mqtt.md` is the operator's view. The short form:

**Two axes per node** (`plane::model`). The *rail* is what the plane's
slot status word says: `off`, `on`, `starting`, `fault` (OV latched,
power limit tripped, retry limit, or the unit's hot-swap latched off),
`absent` (no module, or no unit board), `unknown` (the plane is not
answering). The *host* is what the plane makes of the front-panel power
LED: `off`, `on`, `sleep` (the LED blinks), `unknown`.

**A dark LED needs evidence.** The unit board's TLP291 reads an
unconnected front-panel cable exactly like a dark LED, so a dark LED is
reported as `host: off` only when either the LED has been lit since this
rail-on (a sticky `host_seen` flag, which is why a host that shuts
itself down to a tiny standby draw does not flap) or the slot draws at
least `nodes.host_detect_w` (default 3.0 W, above a module's ~2 W idle
and below any motherboard's standby). `0` lets the LED decide alone.
The second threshold, `nodes.host_running_w` (default 15.0 W, above a
host's standby draw plus a module's idle loss and below the lightest
running host), is the other direction: an `off`
whose slot still draws more than that is taken to hold a running host
and the rail is cut, because `force_off` always ends with the rail down.

**Per-node settings** (`node::NodeSettings`, the `nodes` section, a list
keyed by node id so the settings of an unplugged plane survive):
`name`, `boot_policy` (`leave` / `on` / `off`), `led_sense` (trust the
plane's LED reading at all), `front_panel`, `t_soft_off_s` (default 120,
at most 3600) and `escalation` (`none`, `hold`,
`hold_then_cut`; the default holds PWR for five seconds and then cuts
the rail if the host is still lit).

**A node with `front_panel: false`** has no PWR, RST or LED cabled at
all. The verbs then map onto the rail alone: `on` is `power_on`, `off`
and `force_off` are a hard cut, `cycle` is the two around a wait,
`reset` and `press` are refused, `led_sense` is ignored and the host
axis stays `unknown`. Such a node is set to power on after AC loss in
its BIOS, so the rail is its switch.

**Verbs** (`msg::CommandKind`, one plane job each): `on`, `off`,
`force_off`, `force_button_off`, `force_power_off`, `reset`, `cycle`,
`press`, `on_all` (staggered), `power_on`, `power_off`, `clear_latch`,
plus `unit_reset` and `plane_reboot` on a unit or plane target, and
`plane_log` to pull a plane's own log ring. A command answers `accepted`
with its plane job id and the outcome lands in
`state.nodes[i].last_job` and on the MQTT `ack` topic. A command for a
node, unit or plane that is not present is refused at once.

**The poll schedule** (`plane::client`): the dispatcher calls
`PlaneClient::poll` every 50 ms. Discovery reads INFO on 0x30-0x37 at
the first poll and every 10 s for the addresses that have no plane - one
try per empty address, since nothing answers there. STATUS and SUMMARY
are 1 Hz per plane (spread over the second), SLOT and UNIT every 10 s or
at once when a summary or an event shows a change, INFO on a 60 s
backstop, SYNC once a second on a CAN link. Each poll has a transaction
budget and the planes are served from a moving cursor, so no plane can
starve the others.

### Boot policy and the intended-off set

Two mechanisms, and the order between them was settled on the bench on
2026-11-29 after a 48 V cycle brought three nodes back on.

**The intended-off set** (`plane::intent`) is the nodes the controller
last commanded rail-off: `power_off` always, and `off` / `force_off`
when the rail really ended up down (the client waits for the next
summary to see the ENABLED bit, because a host that obeyed its button
keeps its standby rail and needs nothing re-applied). A node leaves the
set as soon as something is asked that ends with the rail up (`on`,
`on_all`, `power_on`, `cycle`, `clear_latch`), whatever that verb's
outcome. A plane reporting a slot enabled by some other hand does not
change the set: the set is what the controller asked for, not what it
sees. The set is kept in NVS (written on change only), so it survives a
restart of either end, and when a plane says it lost its intended state
the controller re-applies OFF to the nodes in it. A 500 ms hold after
every finished job keeps the re-apply from answering its own cut.

`on`, `power_on`, `cycle` or `clear_latch` for a node that is **not
present** but is in the set takes it out and answers `cleared`, with no
plane job: that is how a re-addressed plane's old node ids get cleaned
up. A node that is not in the set gets the usual "absent" refusal.

**Boot policy** (`boot::BootPolicyWatch`) runs once per *plane* boot and
never on the controller's own restart. A plane the controller is already
watching has booted when its boot count moves or when it raises the
"intended state lost" flag of a core power loss. A plane seen for the
first time since the controller started is by itself **not** a trigger -
that is the "never on its own boot" case - unless it says it lost its
intended state *and* has been up for less than 60 s, which is the site
power loss that took the controller with it. The policies are applied
3 s after the boot is seen, so the plane's slot reports have arrived.

**The intended-off set wins.** A node in the set is left alone when the
policies run, whatever its policy says; the skip is logged at `warn`
(`boot policy on skipped, node N intended off`) so it shows at the
default log level. The set is read at the moment the policies run, so
the order in which NVS, the plane reports and the settle timer land
cannot change the answer.

## HTTPS page and API

HTTPS on 443 with the device certificate; plain HTTP on 80 serves only
`/id` (while `sec.id_on_plain_http` is true) and a redirect. One admin
password (PBKDF2-HMAC-SHA256, 20k iterations, per-device salt), a
session cookie for the page and `Authorization: Bearer <token>` for
scripts, `sec.max_login_fails` failed logins (5) then a
`sec.lockout_s` lockout (60 s). The salt is minted once and then kept:
API tokens are hashed with it too, so changing the password - over the
API or with the console's `set-password` - leaves existing tokens
working. Tokens are 32 random bytes and stored as `s256:` +
SHA-256(salt || token): a slow KDF adds nothing for them and cost ~1.7 s
per request per token. A token stored by older firmware (plain PBKDF2
hex) still works and is rehashed on first use. The password hash pauses
one tick every 500 rounds (`api::set_kdf_pause`), so queued logins
cannot starve the idle task into a task-watchdog reset.

`GET`, `HEAD`, `POST`, `PUT` and `DELETE` are registered; `HEAD` answers
every `GET` route, for monitoring tools that probe with it.

`/api/v1/...` carries the same command vocabulary as MQTT, because both
go through one dispatcher in `granite-core`. The route table is
`api::Route` (`granite-core/src/api.rs`): status, state, nodes, planes
(`/planes`, `/planes/<n>`, `/planes/<n>/units`, `/planes/<n>/log`),
config sections (with staging and confirm for anything that can cut the
session), export/import, rules, firmware upload / rollback /
mark-valid, reboot, factory reset, security (password, tokens,
fleet key, certificate, Modbus allow-list, broker credentials), log
tail, the crash record (`GET /api/v1/crash`, `POST /api/v1/crash/ack`),
the raw coredump, probe re-scan and recovery.

A node action answers `accepted` at queue time and the outcome lands in
`state.nodes[i].last_job` and on the MQTT `ack` topic.
`POST /api/v1/nodes/<n>/<action>?wait=1` holds the HTTP reply until that
command id finishes and answers with the outcome instead (400 with the
error when it failed). Two caveats, both in `http.rs`
(`ChannelDispatcher::wait_for`, `WAIT_CAP`): the wait is
`min(api::ACTION_WAIT_MS, WAIT_CAP)` = 30 s and then falls back to the
`accepted` reply, and ESP-IDF's HTTP server runs one task here, so a
waiting request answers nothing else - the setup page included - until
the action is done. It is a convenience for scripts, not the way the
page works. The wait itself holds no lock: `wait_for` records the
command id and returns, the handler drops every platform guard (the
configuration write guard included, so the MQTT worker and the sense
task keep reading it), and only then reads the same event bus the MQTT
ack is built from.

The page itself is plain HTML/CSS/JS from `firmware/web/` (one
document, no framework, no external resource), gzipped into the image by
`web/build.sh`; `granite-sim serve --assets ../web` serves it from disk
for editing. It was brought up to this API on 2026-11-29: the node
table reads the two axes, per-node settings are keyed by node id, the
rules editor knows every source and verb, and the crash record has a
banner of its own plus a card on the Firmware page. See `web/README.md`
and
`../site/src/operation/setup-page.md`. Known gaps, API-only for now:
the `switch` / `switch2` sections, the `sys` section, the login policy
and the plane log.

## MQTT

Operator guide (topics, the command envelope, acks, every verb, config
sections, recipes, troubleshooting): [`docs/mqtt.md`](docs/mqtt.md).
ADR 0001 component 7 is the design; `granite-core/src/msg.rs` is the
implementation and its tests are the payload fixtures.

Off by default. Configured on the MQTT page (or by `config_set`): host,
port (8883), TLS with a CA in PEM, username plus password or a client
certificate, QoS, keepalive, `t_state_s`, `site`.

Topic root `<topic_root>/<site>/<device>`, default
`granite/default/granite-xxxxxx`:

| Topic | Dir | Retained | Payload |
|---|---|---|---|
| `.../status` | out | yes | online, fw, ip, uptime, boot reason, heap; the LWT writes `{"v":1,"online":false}` |
| `.../state` | out | yes | full snapshot, on change (coalesced 200 ms) and every `t_state_s` |
| `.../crash` | out | yes | the crash record, on connect and after every change (ADR 0007) |
| `.../event` | out | no | `kind`: node_state, accepted, action_done, action_failed, plane, switch, rule_fired, fault, ota, security, sys |
| `.../log` | out | no | one JSON line per log record at or above `sys.log_level` |
| `.../cmd` | in | - | `{"v":1,"id":..,"action":..,"target":..,"args":{..}}` |
| `.../ack/<id>` | out | no | published when the action *completes* |
| `.../switch/counters`, `.../switch2/counters` | out | no | per-port totals plus pps and bit/s, every `switch.poll.counters_s` |

A commit-confirm cycle can be finished over MQTT: `config_set` stages a
section that affects reachability, `config_confirm` promotes every
staged section (the same promote the setup page's confirm does, acked
with the section list in `data`) and `config_revert` puts them back
without waiting out `net.t_confirm_s`. Both answer `nothing is staged`
when nothing is.

The worker thread runs whatever `mqtt.enabled` says: with no broker to
talk to it idles on the configuration, and it rebuilds its client as
soon as the live `mqtt` section stops matching the one it connected
with. Changing or enabling a broker therefore needs no reboot, and a
staged section gets a real connection attempt inside its confirm window.
`mqtt.auto_confirm_on_connect` promotes the staged section the moment
that attempt succeeds; otherwise the config-watch thread puts the stored
section back when the window passes. Reconnects walk an exponential
ladder (1 s to 60 s) and `mqtt_connected` goes into the snapshot the
rule engine reads, so rules that watch the broker work. A saved
`sys.log_level` applies at once, not after a reboot.

## Modbus TCP

Off by default, and it refuses to listen without an IP/CIDR allow-list:
Modbus has no authentication. Port, unit id, maximum connections and the
allow-list are the `sec.modbus` section; enabling it (or editing the
allow-list) takes effect within about 5 s, no reboot.

The register map is [`docs/modbus_map.md`](docs/modbus_map.md),
generated from `granite-core/src/modbus_map.rs` with
`cargo run -p granite-sim -- modbus-map`. It is **version 2** (input
register 14) and sparse: one block per node 1-64 and per plane 0-7, a
command word and a coil per node, the fault word in input register 13
(now with bits 8 and 9 for the block switches and bit 10 for an
unacknowledged crash), the crash registers 17-19, and exception 2 for
every address that is not listed - the rev C node registers included.
The version exists because the RS-485 duck protocol will reuse the same
semantics.

## The block switch

Operator guide, with every key, the confirm cycle, recipes and
troubleshooting: [`docs/switch.md`](docs/switch.md). Design and
reasoning: `docs/adr/0006-block-switch.md`.

Off by default, and **read-only** when it is on. A controller can serve
two blocks, so there are two identical sections, `switch` and
`switch2` (ADR 0006 component 26); both are staged and confirmed like
`net` and `mqtt`, because a VLAN or address change can cut the
controller off exactly like a change to its own interface.

The firmware side is one worker thread that owns every byte going to
either switch (`granite-fw/src/switch/`); what a page
means, what a write looks like and what a reconcile plan is live in
`granite-core/src/switch/` and are host-tested against pages captured
from a real unit. With `manage` false the worker only polls and
publishes; with `manage` true the desired state is applied to the
switch's running configuration without saving, and only a confirm calls
`save.cgi`, so the switch's flash always holds the last confirmed
configuration.

The invariants worth knowing before reading the guide: the uplink port
and the port the controller's own MAC is seen on are protected from a
re-VLAN or a disable unless the command says `"force": true`; VLAN 1 is
the block's management VLAN and only those two ports may carry it
(report only - a revert has to be able to put it back); drift from
`desired` is an event and is only corrected when `enforce` is true; and
which units may be written is a static profile table, one row per
(model, firmware), with one row today (SL902-SWTGW218AS on V200.1.8).
Anything else is monitored while its pages parse and never written.

## The crash record

ADR 0007, built and bench-tested on 2026-11-29. After any unplanned
restart an operator can find out why, what and when without USB and
without having been subscribed at the time.

- A panic hook writes the message and the task into RTC no-init memory;
  the heartbeat keeps a second frame with the uptime and the version of
  the running image. Both frames carry a magic and a CRC-32, so a cold
  LP-RAM is never read as a message.
- The next boot turns the reset reason, that panic message and the
  ESP-IDF coredump summary into a record in the `crash` NVS namespace,
  with counters: total and unacknowledged.
- Reasons are `panic`, `task_watchdog`, `int_watchdog`, `brown_out` and
  `unknown`. `power_on`, `software` (a reboot command, an OTA, a factory
  reset) and `external` are **planned** and write no record. `external`
  is the reset pin, a JTAG debugger or the USB Serial/JTAG peripheral -
  opening the controller's console port resets the C6, and that must not
  look like a crash.
- It is exposed everywhere: `GET /api/v1/crash`, the `crash` block of
  `GET /api/v1/status`, a banner on the setup page, the retained
  `<base>/crash` topic, Modbus input registers 17-19 plus fault bit 10,
  and the console's `crash` / `crash ack` / `crash clear`.
- `sys.coredump_report` still gates the one `sys` event on the first
  broker session after a crash, and `GET /api/v1/coredump` still streams
  the raw partition.

Uptime-before-the-crash is only as fresh as the last 10 s heartbeat, so
a crash just after boot reports none.

## OTA, signing and probation

Two OTA slots of 0x3D0000 bytes each and no `factory` partition,
ESP-IDF `esp_ota_*`, rollback enabled in the bootloader.

- **Push**: the Firmware page uploads a `.bin` over HTTPS
  (`POST /api/v1/firmware/upload`, authenticated, streamed into the slot
  in 2 KB chunks so the whole image never sits in RAM).
- **Pull**: the `ota` command over MQTT (or the API) takes
  `{"url":..,"sha256":..}` and the controller fetches it over HTTPS
  itself, using the MQTT CA.
- **Progress**: both paths publish `ota` events on the event topic:
  `started` (progress 0), `downloading` every 10 % of a known
  Content-Length or every 256 KiB without one, then `verified`, and
  after the reboot `pending_verify` and `valid` (or `failed` /
  `rolled_back`).
- **Link kind**: the image carries which plane link it drives, and an
  upload of an image for the other one is refused with HTTP 400 and an
  `ota failed` event, like a hash mismatch. The marker is a 24-byte
  tagged struct in the image's read-only data
  (`granite-core/src/link_kind.rs`: a 16-byte magic, a format version,
  the kind, its complement, a CRC-32), and the upload path searches the
  stream it is writing for it. **An image with no marker is refused
  too** - an image from before the links split is exactly the case the
  guard exists for. So the first FD image goes onto a board over USB,
  and every image after it over OTA. `esp_app_desc_t` was the
  alternative and is not usable: its `version` is pinned to the crate
  version by `build.rs` and comes from a file the ESP-IDF build reads
  before cargo features exist, and `project_name` has no sdkconfig
  symbol at all.
- **Probation**: a new image boots `pending_verify` and must, within
  `sys.t_validate_s` (default 10 min), have (a) brought its plane link
  hardware up, (b) got link and an IP, and (c) either connected to the
  configured broker or served an authenticated HTTPS request. Then it
  marks itself valid; otherwise it marks itself invalid and reboots, and
  the bootloader falls back to the other slot - which, with no
  `factory` partition, is the last resort: if it is invalid too, the
  board needs USB.
  A step nobody can satisfy is not required: with MQTT disabled the
  broker step is not armed, so an authenticated HTTPS request is what
  confirms such an image. Step (a) is what `link-bench` turns into a log
  line for a bench board with no MCP2518FD. The LED blinks at 4 Hz
  while an image is on probation, and `ota-mark-valid` on the console
  confirms it by hand.
  The hardware backs this up: the bootloader's RTC watchdog stays on
  into the app (`CONFIG_BOOTLOADER_WDT_DISABLE_IN_USER_CODE`). A
  confirmed image switches it off at the top of `main`; an image on
  probation keeps it at 60 s for early boot, then `t_validate_s` + 60 s,
  and switches it off when it confirms. An image that hangs before it
  can roll itself back is reset by the watchdog, and the bootloader
  rolls it back (`boot-hang-test` is that exercise). Any other binary
  built with this sdkconfig must call
  `platform::ota::rtc_watchdog_at_boot()` first (the hwtest example
  does) or it resets after 9 s.

### Making the `.bin`

The cargo build produces an ELF, not an image: the application `.bin`
the two paths above want is made from it with espflash. The ESP-IDF
build under the target directory does **not** contain one - it only
produces `build/bootloader.bin` and `build/partition-table.bin`,
because the app itself is linked by cargo, not by the ESP-IDF project.
There is a `libespidf.bin` under `build/esp-idf-sys-*/out/build/`; it is
the esp-idf-sys stub project (about 150 KB, no Rust code in it) and must
never be pushed as an image.

```sh
cd firmware/granite-fw
cargo build --release
espflash save-image --chip esp32c6 \
    target/riscv32imac-esp-espidf/release/granite-fw granite-fw.bin
sha256sum granite-fw.bin      # the sha256 the pull command needs
```

Verified with espflash 4.6.0 on 2026-10-10, and used for the bench
controller's OTA pulls since: `esptool.py --chip esp32c6 image_info
granite-fw.bin` reports a valid checksum and validation hash. Do not
pass `--merge`: that bundles the bootloader and the partition table and
pads to the flash size, which is a full-flash image, not an OTA one.

For a build with signing on (below), the image needs the signature
block appended afterwards, because espflash writes the plain image and
the signing happens in the ESP-IDF build, which never sees this app:

```sh
espsecure.py sign_data --version 2 --keyfile signing_key.pem \
    --output granite-fw-signed.bin granite-fw.bin
espsecure.py verify_signature --version 2 --keyfile signing_key.pem \
    granite-fw-signed.bin
sha256sum granite-fw-signed.bin
```

`sign_data` pads the image to the next 4 KB boundary itself ("Padding
data contents by N bytes so signature sector aligns at sector
boundary") and appends a 4 KB signature sector, so no `--secure-pad-v2`
step is needed. Verified on 2026-10-10 with esptool/espsecure 5.3.1
against an unsigned release image: sign, then `verify_signature`
reports "Signature block 0 verification successful", and `image_info`
still reports a valid image. ESP-IDF v5.5.5 ships its own
`espsecure.py` in `.embuild/espressif/python_env/*/bin/`, which takes
the same `sign_data` / `verify_signature` subcommands; standalone
esptool 5.x prefers the dashed spelling (`sign-data`) and warns about
the underscore one.

**Unverified**: that a board built with `sdkconfig.defaults.signing`
accepts such an image over OTA, and whether the bootloader the signing
build produces is itself signed. That needs a signing build (a full
ESP-IDF reconfigure) and a bench board.

App signing (ECDSA P-256, OTA signature verification, no Secure Boot and
no eFuse burning) is an **opt-in**: the options live in
`granite-fw/sdkconfig.defaults.signing`, not in `sdkconfig.defaults`,
because the ESP-IDF build fails when signing is on and no private key
exists. Generate a key outside the repo or in the crate root (`*.pem` is
gitignored, and the key belongs in your secret store, not in git):

```sh
# espsecure.py ships with ESP-IDF (.embuild/espressif/python_env/.../bin)
espsecure.py generate_signing_key --version 2 --scheme ecdsa256 \
    firmware/granite-fw/signing_key.pem
```

Then build with signing enabled:

```sh
cd firmware/granite-fw
env ESP_IDF_SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.defaults.signing" \
    cargo build --release
```

`CONFIG_SECURE_BOOT_SIGNING_KEY` in that file points at
`signing_key.pem` relative to the crate root. Losing the private key
means no more OTA for boards built with its public key, and a submerged
board cannot be reflashed over USB - keep it backed up.

How signing surfaces at runtime: the console's `status` and the status
page print a `signing` line. On a signed build it reads `signed images
required, key id <8 hex>`, where the key id is the first digits of the
running app's ELF SHA-256 (`esp_app_get_elf_sha256`) - the same value
`espflash` prints as `ELF file SHA256` at boot, so an operator can match
a running image against the one that was pushed. On an unsigned build it
says so plainly. There is no eFuse involved either way: Secure Boot V2
and flash encryption stay off (ADR 0001 component 11).

## Network behaviour

- **AutoIP** is lwIP's, not the firmware's: `CONFIG_LWIP_AUTOIP=y` plus
  `CONFIG_LWIP_AUTOIP_TRIES=10` makes lwIP add an IPv4 link-local
  address about 31.5 s after link-up (ESP-IDF's DISCOVER backoff) while
  DHCP keeps retrying - the 30 s window ADR 0001 component 6 asks for.
  The firmware reports the result (`mode autoip` in `net`) by
  recognising 169.254/16. lwIP 2.2 as shipped with ESP-IDF v5.5 never
  stops AutoIP when DHCP binds, and its `autoip_stop` leaves the
  address probe running, which then overwrites the lease with a
  link-local address (seen on rev C, 2026-11-04). The local component
  `components/granite_lwip` (`granite_autoip_yield`) takes the probe
  off the ACD list and stops AutoIP on every routable address, and
  `platform::net` restarts DHCP as a backstop if a link-local address
  still replaced a lease.
- **SNTP** uses `esp_netif_sntp_*` rather than esp-idf-svc's `EspSntp`,
  because only that API can take the server from DHCP option 42
  (`CONFIG_LWIP_DHCP_GET_NTP_SRV=y`). Until the first sync the clock is
  set to the firmware build time, so TLS not-before checks pass.
- **mDNS** comes from the external `espressif/mdns` component. It
  advertises `_https._tcp` and `_granite._tcp` on 443 with
  `id=<device id>`.
- **Commit-confirm**: a staged `net` section is applied live while the
  old value stays in `cfg`, so a reboot reverts by doing nothing. If the
  confirm does not arrive within `t_confirm_s` the firmware reboots into
  the stored configuration.
- **Dead-man**: a static address with no gateway answer and no accepted
  connection for `t_deadman_s` (default 1 h, 0 = off) starts DHCP, which
  *replaces* the static address (esp_netif has no second-address mode).
  The static address comes back on the next reboot, because it is what
  the stored configuration still holds. With an empty `net.gateway`
  there is nothing to probe, so the timer stays disarmed and says so
  once.

## Memory

ADR 0001 component 27. The ESP32-C6 has no external RAM and a failed
Rust allocation aborts the firmware, so the two heavy consumers are
serialised and the margin is reported.

- **The gate** (`platform/mem.rs`): one token taken with a timeout and
  released by a guard on drop. Holders are an OTA pull for its whole
  call (20 s wait, TLS handshake included), a firmware upload while its
  slot is open (5 s wait, then `busy`), and one block-switch request
  from the connect to the end of its parse (15 s budget). A switch pass
  that does not get the token stops without counting a failure against
  the switch. A waiting taker feeds the task watchdog, and a
  re-entrant take is refused rather than waiting for itself.
- **The switch page buffer**: 12 KB, allocated once when the worker
  starts and reused for both switches; a longer page is an error of that
  request. No page outlives its parse.
- **`status.heap`**: `{free, low, largest}`, published with the status.
  `granite_core::heap::HeapWatch` is the edge detector (32 KB free,
  16 KB largest block, hysteresis a quarter of the threshold) and the
  heartbeat publishes one `sys` / `heap_low` or `heap_ok` event per
  crossing.

## Testing on a devboard

A bare ESP32-C6 devboard has no W5500 and no MCP2518FD. Three features
make it useful anyway; `devboard` bundles the two that belong in a
running image (`wifi-dev`, `rgb-led`) plus `link-bench`. None of them
belongs in an image that goes on a board.

**`hwtest`** - the hardware layer's bring-up exercise (ADR 0001,
"Bring-up order on hardware"), as an example binary rather than wired
into `main`:

```sh
cd firmware/granite-fw
cargo build --release --features hwtest --example hwtest
espflash flash --monitor --port /dev/ttyACM0 \
    target/riscv32imac-esp-espidf/release/examples/hwtest
```

It proves, in order, that `hw::init` on a board with nothing on I2C logs
and returns instead of panicking; that the plane link answers (in an FD
build the MCP2518FD came up and a read of plane 0x30 times out on an
empty bus, in an I2C build the stub NAKs); that the dry inputs are
unwired and say so; that the probe bus enumerates to an empty list; and
that VIN, the board temperature, the external bus scan and the LED
patterns all answer.

**`wifi-dev`** - Wi-Fi station instead of the W5500, so HTTPS, MQTT,
Modbus and OTA can be exercised without a controller board. The network
thread brings up the `sta_default` netif and everything above it
(NetStatus, hostname, mDNS, SNTP, commit-confirm, the dead-man) runs on
it unchanged. Credentials are build-time, not configuration: they belong
to the bench, not in a board's NVS, and a missing one has to break the
build rather than produce an image that cannot reach anything.

```sh
cd firmware/granite-fw
GRANITE_WIFI_SSID=bench GRANITE_WIFI_PASS=hunter2 \
    cargo build --release --features wifi-dev
```

Without the two variables the build stops with a message naming them.
Known limits, all deliberate: `esp_wifi` gets no NVS partition (the
store owns the one default partition handle), so RF calibration is
redone every boot; a dropped association is retried every 10 s with no
backoff and no roaming; WPA2-PSK or open only.

The default build has **no radio code in it**: `platform::wifi_dev` is
not compiled, the W5500 is the only network path, and ADR 0001's
"Wi-Fi and BLE stay off" still describes the shipped image.

**`rgb-led`** - the status LED patterns mirrored in colour on the
addressable WS2812 that an Espressif C6 devkit carries on GPIO8
(DevKitC-1 and DevKitM-1), *in addition to* the plain GPIO1 LED. On a
bench it is the only LED that says which pattern is running without
counting blinks:

| pattern | colour | rate |
|---|---|---|
| heartbeat, healthy | green, tinted towards cyan while the broker session is up | breathing, 1 Hz |
| no link | amber | 0.25 Hz |
| OTA image pending validation | blue | 4 Hz |
| busy: a command is running on a plane | white | solid |
| fault | red | 2 Hz |
| off | dark | - |

```sh
cd firmware/granite-fw
cargo build --release --features rgb-led
GRANITE_RGB_GPIO=2 cargo build --release --features rgb-led   # other devkit
```

Brightness is capped at 40/255 on purpose. `GRANITE_RGB_GPIO` moves the
data line (the pin differs between devkit revisions); the default is 8,
and a value that is not a decimal pin number fails the build. The bit
stream is RMT, the same peripheral the DS18B20 probes use through the
Espressif `onewire_bus` component: both sit on the ESP-IDF v5 RMT
driver, so the IDF allocates the channels (the C6 has two TX channels
and 1-wire takes one TX and one RX) and the firmware still boots with
the probe bus up. Each pattern transition is logged once, as
`rgb: heartbeat (green, breathing 1 Hz)`.

The fault pattern is the one thing this feature adds above the plain
LED: ADR 0001 fixes four meanings for the status LED and "a fault is
present" is not one of them, so `LedPattern::Fault` is only ever
selected in a build that has `rgb-led`. What it means now is a plane
that stopped answering or a node in fault - the rev C expander and sense
bits are gone with the rev C node section - so a bare devkit, which has
no plane either, sits on red a second after boot and stays there. That
is the honest reading, not a bug; the monitor says which pattern is on
the LED either way.

**`devboard`** - `wifi-dev`, `rgb-led` and `link-bench`, i.e. everything
a bare devkit wants. `link-bench` is in there because a devkit has no
MCP2518FD, and without it every image would fail the link-hardware step
of its probation and roll back:

```sh
cd firmware/granite-fw
GRANITE_WIFI_SSID=bench GRANITE_WIFI_PASS=hunter2 \
    cargo build --release --features devboard
```

## The simulator

`granite-sim` runs the real `granite-core` - the plane client, the
actuator jobs, the rule engine, the dispatcher, the HTTP route table -
against fake hardware and fake planes that run the real `plane-logic`,
and serves the real setup page over HTTPS with a per-run certificate:

```sh
cd firmware
cargo run -p granite-sim -- serve                 # https://127.0.0.1:8443
cargo run -p granite-sim -- serve --assets ../web # page from disk
cargo run -p granite-sim -- serve --link can --drop-every 50
cargo run -p granite-sim -- modbus-map > docs/modbus_map.md
cargo run -p granite-sim -- keygen                # fleet recovery key
cargo run -p granite-sim -- recover <host>        # fleet recovery request
```

`--link i2c|can` picks the transport under the plane protocol and
`--drop-every N` loses every Nth CAN frame, so the reassembly and
resend paths can be exercised. The browser experience and the API
contract are the ones the firmware serves, so page and client work needs
no board. `granite-sim/README.md` has the scenario file format and a
curl walkthrough of first setup.
