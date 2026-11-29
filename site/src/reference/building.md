# Building and flashing

A condensed version of the firmware README (`firmware/README.md` in the
repository), which stays authoritative for toolchain versions and the
devboard features.

## Layout

`firmware/Cargo.toml` is a workspace with five members; `granite-fw`
and `plane-fd` are excluded on purpose and built on their own, because
each has its own target, linker and `.cargo/config.toml` (ESP-IDF for
the controller, `thumbv6m-none-eabi` for the plane core).

| Path | What |
|---|---|
| `firmware/granite-core` | Hardware-independent controller core: the plane client (discovery, polling, plane jobs, events, config push, plane firmware updates), node settings, rules, config, messages, HTTP handlers, Modbus map. Host-tested with `cargo test`. Workspace member. |
| `firmware/granite-proto` | The plane link wire format (frames, records, CRCs), `no_std`, shared by the controller and the plane. Workspace member. |
| `firmware/plane-logic` | The hardware-free core of the plane firmware: plane model, sequencer, unit discovery and polling, link handler, update state machine, drivers for the unit board chips. `no_std`; builds for `thumbv6m-none-eabi`, and with the `sim` feature runs on the host. Workspace member. |
| `firmware/mcp2518fd` | Driver for the MCP2518FD CAN FD controller, used by the controller's `link-canfd` image and the plane core. Workspace member. |
| `firmware/granite-sim` | Host simulator: the real core and the real setup page over a fake controller, with fake planes that run the real `plane-logic`. Also `keygen`, `recover`, `modbus-map`. Workspace member. |
| `firmware/granite-fw` | The ESP-IDF binary for the controller. Not a workspace member. |
| `firmware/web` | The setup page (plain HTML/CSS/JS), gzipped into the image by `build.sh`. |
| `firmware/docs` | The architecture decision records and the generated Modbus map. |

The plane core application for the STM32G070 is `firmware/plane-fd`,
board glue over `plane-logic`. Like `granite-fw` it is excluded from
the workspace and built on its own (target `thumbv6m-none-eabi`). Its
bootloader `plane-boot` is not written yet, so a plane image is flashed
whole over SWD and cannot yet be updated over the link.

## Toolchain

Rust **nightly-2026-10-08** with `rust-src` (the ESP32-C6 is RISC-V,
so upstream nightly plus `build-std`, not the Xtensa `esp` toolchain),
`ldproxy`, `espflash`, cmake, ninja, python3 and git for the ESP-IDF
build, and libclang 21 for bindgen. The first build downloads ESP-IDF
v5.5.5 into `~/.espressif`.

```sh
rustup toolchain install nightly-2026-10-08 --profile minimal -c rust-src -c clippy
cargo install ldproxy espflash
export LIBCLANG_PATH=/usr/lib/llvm21/lib   # when the system clang is newer (Arch: clang21)
```

The nightly is pinned in `granite-fw/rust-toolchain.toml`, so cargo
picks it up inside `granite-fw`. Later nightlies do not build the
controller (std fails on the ESP-IDF `stat` fields, or rustc panics in
esp-idf-svc), and libclang 23 breaks the esp-idf-sys bindings; the
firmware README, "Toolchain install", has the details and how to move
the pin.

## Build

```sh
cd firmware/granite-fw
cargo build --release
```

Output: `target/riscv32imac-esp-espidf/release/granite-fw` (an ELF;
espflash converts it while flashing). Features `wifi-dev`, `rgb-led`,
`devboard` and `hwtest` are for bare devkits only, `link-bench` lets an
image confirm itself without its link hardware (it turns off the
validation gate that rolls back an image that cannot see its
MCP2518FD; `devboard` pulls it in), `rev-c` is the rev C bench board
(`link-i2c` under that name, built with `--no-default-features`), and
the `*-test` features are bench fault injections. None of them may be
in an image that goes on a controller.

Each image drives exactly one plane link, chosen by a cargo feature:
`link-canfd` (the default) for controller-fd, `link-i2c` for the rev D
board, which was never built. **Flash `link-canfd`.** The image
carries its link kind, and an over-the-air upload of an image of the
other kind, or with no marker, is refused (HTTP 400 and an `ota failed`
event), so the first `link-canfd` image goes onto a board over USB.
The CAN FD link has run on the bench since 2026-11-25: a controller-fd
drives a plane core over it, with one plane on the bus so far.

Optional at build time:

- `FLEET_RECOVERY_PUBKEY="$(cat fleet-recovery.pub)"` bakes the fleet
  recovery public key into the image.
- `ESP_IDF_SDKCONFIG_DEFAULTS="sdkconfig.defaults;sdkconfig.defaults.signing"`
  enables OTA signature verification; it needs `signing_key.pem` in the
  crate root, generated with `espsecure.py generate_signing_key
  --version 2 --scheme ecdsa256`. Keep that key out of git and backed
  up.

## Flash

```sh
cd firmware/granite-fw
espflash flash --monitor --port /dev/ttyACM0 \
    --bootloader target/riscv32imac-esp-espidf/release/build/bootloader.bin \
    --partition-table partitions.csv \
    --target-app-partition ota_0 \
    --erase-parts otadata \
    target/riscv32imac-esp-espidf/release/granite-fw
```

- `--bootloader` is required so the chip gets the ESP-IDF-built
  bootloader with rollback enabled, not espflash's bundled one.
- `--partition-table` is required because the table is applied at
  flash time; without it there are no OTA slots.
- `--target-app-partition ota_0` names the slot to write: there is no
  `factory` partition, so espflash has no default app slot.
- `--erase-parts otadata` makes the bootloader run the image just
  flashed rather than the slot a board with OTA history last booted.
  It is also what moves a board off the older layout (`factory` plus
  2.5 M slots) onto the current one.
- `nvs` is never written by a flash and keeps the same offset in both
  layouts, so configuration, the device certificate and the recovery
  token survive; `espflash erase-parts nvs` wipes them on purpose.

Partitions (8 MB): `nvs` 192 K at 0x9000, `otadata` 8 K at 0x39000,
`coredump` 64 K at 0x3B000, `ota_0` 0x3D0000 (3,997,696 B) at 0x50000,
`ota_1` 0x3D0000 at 0x420000. No `factory` partition: its space went to
the two OTA slots, because rollback already guarantees that one slot
holds the last image that validated.

## Producing an OTA image

The Firmware page and the `ota` command take an application image
(`.bin`), not the ELF. The ESP-IDF build under the target directory has
no app image either: it produces only `build/bootloader.bin` and
`build/partition-table.bin`, because cargo links the app. (The
`libespidf.bin` under `build/esp-idf-sys-*/out/build/` is the
esp-idf-sys stub project, about 150 KB with no firmware in it - never
push that.) Make the image with espflash:

```sh
cd firmware/granite-fw
ELF=target/riscv32imac-esp-espidf/release/granite-fw
espflash save-image --chip esp32c6 $ELF granite-fw-<version>.bin
sha256sum granite-fw-<version>.bin     # what the pull command needs
```

Do not pass `--merge`: that produces a full-flash image with the
bootloader and the partition table in it, not an OTA image. Check the
result with `esptool.py --chip esp32c6 image_info <the .bin>`; the
checksum and the validation hash must both say valid.

For a build with signature verification enabled, append the signature
block afterwards - espflash writes the plain image, and the ESP-IDF
build that does the signing never sees this app:

```sh
espsecure.py sign_data --version 2 --keyfile signing_key.pem \
    --output granite-fw-<version>-signed.bin granite-fw-<version>.bin
espsecure.py verify_signature --version 2 --keyfile signing_key.pem \
    granite-fw-<version>-signed.bin
sha256sum granite-fw-<version>-signed.bin
```

`sign_data` pads the image to the next 4 KB boundary itself and appends
a 4 KB signature sector, so there is no separate padding step. The
commands above were verified on 2026-10-10 with espflash 4.6.0 and
esptool/espsecure 5.3.1 on a default release build.

Plain (unsigned) images have been pulled over the air onto a bench
controller-fd and came up `valid`. **Unverified:** that a board built
with `sdkconfig.defaults.signing` accepts a signed image over OTA; try
the first one on a bench board.

### Pulling an image on the bench

The procedure that has worked on the bench: serve the `.bin` over plain
`http://` and send the `ota` command with its SHA-256. Plain HTTP saves
the second TLS session's heap on top of the broker's; the hash, which
arrives over the authenticated command channel, is what decides whether
the image is taken. An `https://` URL works as well, but its server
must chain to `mqtt.ca_pem`, the only CA the pull trusts.

```sh
cd firmware/granite-fw
espflash save-image --chip esp32c6 target/riscv32imac-esp-espidf/release/granite-fw granite-fw.bin
sha256sum granite-fw.bin
python3 -m http.server 8099 --bind <workstation ip>     # in this folder
mosquitto_pub -h <broker> -t <topic_root>/<site>/<device>/cmd -m \
  '{"v":1,"id":"ota-1","action":"ota","args":{"url":"http://<workstation ip>:8099/granite-fw.bin","sha256":"<64 hex>"}}'
```

Watch `.../event` for the `ota` phases: `verified` (the controller
then reboots), then `pending_verify` and `valid` once the new image has
passed probation. The Firmware page upload is the alternative without a
broker.

## Plane core firmware

```sh
cd firmware/plane-fd
rustup target add thumbv6m-none-eabi     # once
cargo build --release                    # link-mcp: STM32G070 + MCP2518FD
cargo run --release                      # flash over SWD and watch (probe-rs)
```

`link-mcp` (the default) is the first batch's build: STM32G070CB with
the MCP2518FD on SPI1. `link-fdcan` is for a core fitted with the
STM32G0B1CC instead (same board, FDCAN1), flashed with
`probe-rs run --chip STM32G0B1CCTx`; no such core is in the first
batch. Logs come over RTT (defmt). The firmware README in
`firmware/plane-fd` has the details; the bench wiring is in
[Flash a plane core over SWD](../commissioning/flash-core.md).

## Host tests and the simulator

```sh
cd firmware
cargo test                                   # every workspace member
cargo test -p plane-logic --features sim     # the plane logic on its own
cargo build -p plane-logic --target thumbv6m-none-eabi   # it still builds for the MCU
cargo run -p granite-sim -- serve            # https://127.0.0.1:8443
cargo run -p granite-sim -- serve --scenario granite-sim/scenarios/two-planes.toml
cargo run -p granite-sim -- serve --assets web
cargo run -p granite-sim -- modbus-map > docs/modbus_map.md
```

The `two-planes.toml` scenario puts two simulated planes on the link,
one with all four unit boards, with faults that arrive while it runs;
`granite-sim/README.md` has the scenario format.

## This site

```sh
cargo install mdbook
cd site
mdbook serve --open        # live preview
mdbook build               # static output in site/book/
```
