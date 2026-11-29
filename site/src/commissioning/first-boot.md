# Flash and first boot over USB

Done on the bench with the controller out of the fluid. This is the
only step that needs the USB-C port, and the only one that does not
need a plane: USB-C powers the controller on its own.

## 1. Flash the image

Build or obtain a release image of `granite-fw` for controller-fd:
the **`link-canfd`** image, which is the default build (not a
`link-i2c` image, and not a devboard build with Wi-Fi or RGB
features). Each image drives exactly one kind of plane link and
carries a marker saying which; an over-the-air upload of an image for
the other link kind, or of an image with no marker, is refused. The
first `link-canfd` image on a board is therefore flashed over USB, as
here; every later one can go over the network. Connect USB-C. Then flash
the bootloader, the partition table and the application to `ota_0` in
one go:

```sh
cd firmware/granite-fw
espflash flash --port /dev/ttyACM0 \
    --bootloader target/riscv32imac-esp-espidf/release/build/bootloader.bin \
    --partition-table partitions.csv \
    --target-app-partition ota_0 \
    --erase-parts otadata \
    target/riscv32imac-esp-espidf/release/granite-fw
```

All four flags are required. Without `--bootloader` and
`--partition-table` the chip gets espflash's own bootloader without
rollback support and a partition table without OTA slots. There is no
`factory` partition, so `--target-app-partition ota_0` names the slot
to write; `--erase-parts otadata` makes the bootloader boot it instead
of whatever slot a board with OTA history last used. The details are in
[Building and flashing](../reference/building.md).

The same command moves a board that is still on the older layout (which
had a `factory` partition and 2.5 MB slots) onto the current one.

If the chip does not enter download mode by itself, hold the BOOT test
pad (GPIO9) to GND while applying power, then release it.

The `nvs` partition is never touched by a reflash, so a controller that
was already commissioned keeps its password, certificate, recovery
token and configuration across firmware reflashes over USB.

The planes are not flashed from here. A plane core is flashed on the
bench over SWD; see
[Flash a plane core over SWD](flash-core.md).

## 2. Watch the first boot

Open the console:

```sh
espflash monitor --port /dev/ttyACM0 --elf target/riscv32imac-esp-espidf/release/granite-fw
# or any serial terminal, the baud rate is irrelevant on USB:
picocom /dev/ttyACM0
```

On a controller with an empty `nvs` the firmware prints:

- the device id and MAC (`granite-xxxxxx`), as on every boot,
- **once, on this first boot only**, the **recovery token**: 32 base32
  characters in eight groups of four,
  `XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX`,
- the SHA-256 fingerprint of the freshly generated HTTPS certificate
  (`device cert sha256 ...`, also on every boot),
- a `boot complete: heap ...` line, then a `heartbeat` line every
  10 s.

**Write down the MAC and the recovery token together, now.** The token
is printed again by the `recovery-token` console command for as long as
you have USB access, and shown once on the setup page when the password
is set there (not if you set it from the console). A factory reset
keeps the token but forgets that it was shown, so the first password
set on the page after a reset shows it again. After sealing, that token or a fleet key is the only
way to recover a controller whose password or network is lost.

Expect log lines about the probes, the board temperature sensor and the
plane link. A sensor that does not answer is logged, not fatal; the
console and the network stay up.

**Plane link.** At boot the image logs its link kind
(`plane link: canfd (marker ok)`) and, when it finds the MCP2518FD on
the SPI bus, a `can: MCP2518FD ... up on SPI` line. The `link` console
command prints the link kind and the CAN counters (frames in and out,
timeouts, the discovery scan's unanswered probes, error counters,
bus-off count). `timeouts` should stay at 0: it counts only planes that
are there and did not answer. The scan's `unanswered` climbs by one per
empty address every 10 s, which is normal. A line that says the marker
is wrong or malformed means the build is wrong: flash the right one.

**Current firmware.** The CAN FD link has run on the bench since
2026-11-25, a controller-fd driving one plane core; a full block of
planes on one bus has not been tried yet. An image that cannot bring up
its link hardware (no MCP2518FD
answering) does not confirm itself after an over-the-air update and is
rolled back. The four dry-contact inputs are not mapped to pins in the
firmware yet and report "never read".

## 3. Console checks

```
granite> id
granite> status
granite> net
```

`id` shows the device id, MAC, firmware version, build time and the
certificate fingerprint. `status` shows the link, the OTA slot that is
running and its state, the signing mode, uptime and heap. With no
Ethernet cable the link reads down and the status LED blinks slowly
(0.25 Hz).

Optionally set the admin password here instead of in the browser:

```
granite> set-password <at least 8 characters>
```

Setting the password from the console and changing it on the page are
the same operation: the device salt is minted once and then kept, so
existing API tokens keep working either way.

The full command list is in [Console commands](../reference/console.md).

## 4. Mark the bench image valid

Probation is for images written over the air, so an image flashed over
USB normally boots straight into the valid state. If `status` or the
Firmware page nevertheless shows `pending_verify`, confirm it by hand:

```
granite> ota-mark-valid
```

The Firmware page later shows `ota_0` as the running slot and `ota_1`
empty until the first update.

## Devboard builds

A bare ESP32-C6 devkit without the W5500 can run the firmware with the
`wifi-dev` and `rgb-led` features for exercising the network side.
Those images must never go on a controller board: the Wi-Fi credentials
are baked in and the radio is on. See the firmware README for the
feature set.
