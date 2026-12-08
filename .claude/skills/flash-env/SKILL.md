---
name: flash-env
description: Set up and check a machine (e.g. a laptop on the road) to build and flash the Granite controller firmware (granite-fw, ESP32-C6 over USB) and a plane core (plane-fd, STM32G070 over SWD with an ST-LINK). Use when the user says "can I flash from here", "set up my laptop", "check my toolchain", "flash env", "build the controller / core on this machine", or a granite-fw / plane-fd build fails on a fresh machine.
---

# Granite flash environment

Authoritative sources (read them when something here disagrees):
`firmware/README.md` ("Versions", "Toolchain install", "Build", "Flash and
monitor"), `firmware/plane-fd/README.md`, and the operator page
`site/src/commissioning/flash-core.md`.

## 1. Run the check

From the repo root:

```sh
tools/check-flash-env.sh           # read-only: tools, toolchains, udev, groups
tools/check-flash-env.sh --build   # also builds plane-fd and granite-fw
```

Every `FAIL` line carries its fix. Show the user the output, then fix
the failures in this order (install commands need the user's sudo: ask
them to run them with `! <command>` in the prompt):

| Need | Arch | Other |
|---|---|---|
| cmake, ninja, python3, git, gzip | `pacman -S cmake ninja python git gzip` | distro packages |
| rustup | `pacman -S rustup` | https://rustup.rs |
| nightly-2026-10-08 + rust-src, clippy (controller; pinned, later nightlies do not build) | `rustup toolchain install nightly-2026-10-08 -c rust-src -c clippy` | same |
| stable + thumbv6m-none-eabi + llvm-tools (core) | `rustup target add thumbv6m-none-eabi --toolchain stable; rustup component add llvm-tools --toolchain stable` | same |
| ldproxy, espflash 4.x | `pacman -S ldproxy espflash` | `cargo install ldproxy espflash` |
| probe-rs | `pacman -S probe-rs` | `cargo install probe-rs-tools --locked` |
| libclang **21** (23 breaks esp-idf-sys bindings) | `pacman -S clang21`, then `export LIBCLANG_PATH=/usr/lib/llvm21/lib` | install clang 21, point LIBCLANG_PATH at its lib dir |
| serial access to /dev/ttyACM* | `usermod -aG uucp $USER`, log in again | group `dialout` |
| ST-LINK access | probe-rs udev rules (the Arch package ships them) | https://probe.rs/docs/getting-started/probe-setup/ |

Put `LIBCLANG_PATH` in the shell profile (fish: `set -Ux LIBCLANG_PATH
/usr/lib/llvm21/lib`). Never set `CARGO_TARGET_DIR` in this repo: the
repo's `.envrc` unsets it; without direnv, unset it by hand.

## 2. Build

Run `tools/check-flash-env.sh --build` on a good network link: the first
granite-fw build downloads ESP-IDF v5.5.5 into
`firmware/granite-fw/.embuild/` (several hundred MB) and compiles it.
After that, builds work offline. If the user is about to go offline,
make sure this has passed first. If `LIBCLANG_PATH` changed after a
failed build, the bindings regenerate by themselves on the next build.

## 3. Flash

Controller (USB-C, the C6's USB Serial/JTAG, usually /dev/ttyACM0).
Prefer the script: it installs what is missing, builds, flashes, reads
device id, MACs and the recovery token from the console, and records
them in the KeePassXC database (password field = token), plus a flash
log row. The token is not printed unless `--show-token`:

```sh
tools/flash-controller.sh --entry cph01/pod1-block3 \
    --log ~/Granite/Infra/granite_cph01/flash/README.md
tools/flash-controller.sh --no-flash --entry ...   # record an already flashed one
```

Without `--entry` it writes a mode-600 file under
`~/.config/granite/controllers/` instead. A blank controller reboots
every ~2.5 s (`invalid header: 0xffffffff`): that is normal, the flash
fixes it.

By hand, use the full command; all four extra flags matter (README
"Flash and monitor"):

```sh
cd firmware/granite-fw
espflash flash --monitor --port /dev/ttyACM0 \
    --bootloader target/riscv32imac-esp-espidf/release/build/bootloader.bin \
    --partition-table partitions.csv \
    --target-app-partition ota_0 \
    --erase-parts otadata \
    target/riscv32imac-esp-espidf/release/granite-fw
```

NVS (config, device key, recovery token) survives this. If the board
does not enter download mode, hold the BOOT pad (GPIO9) to GND at power-up.
A deployed controller is better updated by OTA than by cable.

Plane core (ST-LINK on SWD, wiring in `site/src/commissioning/flash-core.md`):

```sh
cd firmware/plane-fd
probe-rs list                     # note VID:PID:serial, pass --probe from then on
cargo run --release               # = probe-rs run --chip STM32G070CBTx
```

If it does not attach, add `--connect-under-reset`. Never power the core
from the probe's 3.3 V pin.

## 4. Things that are not in git

Copy them only if the trip needs them, and only by hand (scp from the
workstation); never commit them:

- `firmware/*recovery_token*`: board recovery tokens.
- `~/.local/share/granite-mqtt/ca.crt`: the bench broker CA (logins are
  in `~/granite-bench-mqtt.txt` on the workstation).
