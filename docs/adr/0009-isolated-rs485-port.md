# Isolated RS-485 port on the controller

**Status**: Proposed
**Date**: 2026-12-11
**Updated**: 2026-12-11 (DE moves from DRY_IN4 to GPIO22 with the W5500
polled, four dry inputs kept; the C6 is at its pin limit; bench test for
the polled W5500)

Related: docs/adr/0003-plane-tile-and-module-interface.md (decision 14:
the ground boundary), docs/adr/0006-plane-link-can-fd.md (decision 4:
controller power from the core's AUX_12V; the TCAN1044V and its STB),
docs/adr/0008-block-switch-12v-supply.md (same isolation reasoning),
docs/block-cabling.md ("Grounds": three domains), docs/handoff-frames.md
(supplies: Changbao CB3000, six per pod; "the block controllers have no
RS485 port, the supplies' Modbus RTU goes through a Modbus TCP to RTU
gateway"), firmware/docs/adr/0001-firmware-architecture.md (component 9,
Modbus TCP; the RS-485 "duck" protocol), firmware/granite-fw/src/modbus.rs
(peer allow-list, unit id handling). Scope: the next controller-fd
revision and granite-fw. No change to core-fd, unit-fd or the supplies.

---

## Context

Each pod has six 48 V supplies (Changbao CB3000) on one bus. They speak
Modbus RTU over RS-485. The plan so far: a bought Modbus TCP to RTU
gateway on the management switch, outside the tank, and a balancing
script (set 48.0 V, log the currents) that talks Modbus TCP to it. The
script does not exist yet; the gateway is not bought.

A pod already has six controllers on the management network, each with a
Modbus TCP server. A seventh box per pod (the gateway) adds a part to
buy, mount, power and secure, while the controller next to the supplies
could do the job with one more port.

What the user showed (2026-12-11): an off-the-shelf "TTL to RS-485,
isolated" module. ADuM5401 (signal isolator with its own isolated DC/DC,
isoPower) on the logic side, a 74HC04 + RC + diode one-shot that turns
the driver on from TXD (no DE pin), a ...485E transceiver, a fixed 120 R
terminator, 2.2-2.4 k bias resistors, 0.5 A PTCs, a 3-electrode GDT and
TVS diodes on A / B, an earth terminal. It works on the bench; two parts
of it should not be copied:

- The RC direction control limits the baud range and can cut the last
  bit of a byte short at low rates.
- 2.2 k bias against the 120 R on board gives ~130 mV idle at 5 V, ~65 mV
  with a far-end terminator: below the 200 mV a standard receiver needs.

Constraints on controller-fd today (netlist, 2026-12-11):

- Board 105 x 50 mm, 4 layers (In1 GND, In2 3V3).
- **Every ESP32-C6-WROOM-1 GPIO is used except GPIO8** (only R27, the
  strapping pull-up). GPIO0 CAN_STB, 1 LED, 2/3 MCP2518FD nCS / nINT,
  4/10/11/15 DRY_IN3/1/2/4, 5 VIN_SENSE, 6/7 local I2C, 9 BOOT,
  12/13 USB, 16/17 1-wire (UART0), 18-23 W5500 on SPI2. GPIO14 is not on
  the module.
- **The C6 is at its pin limit.** 31 GPIOs, 7 taken by the module's
  flash, 22 on the WROOM-1's pads, 3 of those fixed (USB, BOOT). This
  ADR frees its pins by borrowing (STB strapped, W5500 polled); the
  cheap borrowing is then used up. **The next new feature that needs
  pins means a different MCU** (ESP32-P4 with its own Ethernet MAC and
  an RMII PHY instead of the W5500, or an ESP32-S3), not another trick.
- Power: 12 V from the first core's isolated AUX_12V, budgeted at a few
  watts (ADR 0006 decision 4); the controller needs ~2 W today.
- Ground domains (block-cabling.md): bus ground (supplies, units, nodes,
  earthed at the supply), link ground (controller, Ethernet, USB,
  probes), switch output (floating). Link ground must never meet bus
  ground (ADR 0003 decision 14). Where the CB3000's RS-485 common sits
  relative to its 48 V output is **not known**.
- Parts from LCSC stock only.

---

## Decision

1. **One isolated RS-485 port on every controller**, populated on all
   of them. One per pod is configured as the bus master; the others
   keep the port off (driver disabled). Any controller in the pod can
   take over by configuration.
2. **Single-chip isolated transceiver with integrated isolated power.**
   Preferred TI ISOW1412 (low-emission DC/DC, 3.3 V supply, fail-safe
   receiver); fallbacks ADI ADM2587E (isoPower, the integrated form of
   the module's ADuM5401 + transceiver) or Chipanalog CA-IS2092W. The
   pick is made at schematic time on LCSC stock. Supplied from +3V3.
   The bus side (ISO_GND) floats: tied to nothing on the controller.
3. **Real DE, not auto-direction.** UART1 in ESP-IDF's
   `UART_MODE_RS485_HALF_DUPLEX` drives DE from the RTS signal in
   hardware. /RE tied to always-receive, so the transceiver echoes the
   controller's own frames and ESP-IDF's collision detection works.
4. **Pins (3)**:
   - TXD on **GPIO8** (free; R27 pull-up stays, TX idles high, matches
     the strap).
   - RXD on **GPIO0**, freed by **strapping the TCAN1044V STB low** with
     a 10 k resistor to GND. Firmware only ever drives STB low today
     (`hw::can_link`), so nothing is lost but the option of standby.
   - DE on **GPIO22**, freed by **polling the W5500** instead of using
     its INTn (ESP-IDF `poll_period_ms`, esp-idf-svc 0.53
     `SpiEventSource`; default period 10 ms). 10 k pull-down on DE so
     the driver is off through reset and boot. W5500 INTn left open.
     **All four dry inputs stay.** Polling is proven on the current
     controller-fd before the schematic (bench test below); if it fails,
     the fallback is GPIO17 (1-wire on one pin through the RMT), and only
     after that DRY_IN4.
5. **Bus side protection, sized for an indoor cable of a few metres**:
   SM712 (asymmetric -7 / +12 V TVS made for RS-485) across A / B to
   ISO_GND, no GDT, no PTC. The cable never leaves the container.
6. **Termination and bias by solder jumper**: 120 R termination,
   jumper **closed** by default (the controller is one end of the bus).
   Bias footprints (2 x 560 R) present but **DNP**: the chosen
   transceiver's fail-safe receiver handles an idle bus. Populate only
   if a supply's receiver needs bias.
7. **Connector: JST-XH 3p** (A, B, ISO_GND). Deliberately not JST-PH
   3p: that is the probe connector (J4-J7), and a probe lead must not
   fit the RS-485 port.
8. **Firmware: a Modbus RTU master task plus a TCP gateway route.**
   - One task owns UART1 and runs one transaction at a time from a
     queue (request, response or timeout, inter-frame gap).
   - The existing Modbus TCP server forwards any unit id 1-247 to the
     RTU bus. Unit ids 0 and 0xFF stay the controller's own registers, as
     today (`modbus_server.rs` already ignores other unit ids). The peer
     allow-list guards both.
   - **Reads only by default.** Function codes 03 and 04 pass; 06 / 16
     (writes, i.e. setting a supply's voltage) pass only with
     `rs485.gateway_writes = true`. Same stance as the block switch
     (read-only when on).
   - Config section `rs485`: `mode` (off | master, default off), `baud`
     (default 9600), `parity`, `stop_bits`, `timeout_ms`,
     `gateway_writes` (default false). Off means DE held low and no
     UART driver.
   - Status: frames, timeouts, CRC errors and collisions counted per
     unit id, visible on the console and in the snapshot; a Modbus fault
     bit for "collision seen" (a second master on the bus).

The balancing script then talks Modbus TCP to the pod's master
controller instead of a bought gateway. Nothing in the script's plan
changes.

---

## Architecture Overview

### Component Breakdown

1. **Isolated transceiver** (controller-fd, new sheet `rs485`)
   - U-iso: ISOW1412 / ADM2587E / CA-IS2092W, SOIC-16W class.
   - Logic side: +3V3, GND, TXD (GPIO8), RXD (GPIO0), DE (GPIO22),
     /RE to GND. Decoupling per datasheet.
   - Bus side: ISO_VCC (internal DC/DC output, its caps only), ISO_GND,
     A, B.
   - Barrier: no copper of either domain crosses under the package on
     any layer; In1 / In2 planes cut back. Creepage for functional
     isolation (same class as the core's link isolation).
   - Supply current: to read from the datasheet at pick time. Expected
     order: 20-40 mA idle, up to ~70-100 mA transmitting into 54 R, from
     3.3 V. Modbus at 9600 baud transmits a few percent of the time.
2. **Bus side passives**
   - SM712 on A / B; 120 R via solder jumper JP-TERM (closed); 2 x 560 R
     bias, DNP; JST-XH 3p J-RS485.
3. **CAN STB change** (canlink sheet)
   - TCAN1044V STB: from GPIO0 to 10 k to GND. Always normal mode.
4. **W5500 INTn** (ethernet sheet)
   - ETH_INT net removed; INTn not connected. GPIO22 becomes RS485_DE.
5. **granite-fw**
   - `hw::rs485`: UART1 setup in RS-485 half-duplex mode, RTU framing
     (3.5-character gap), CRC, collision and timeout counters.
   - `granite-core`: the RTU transaction type and the gateway policy
     (which function codes, which unit ids) as host-tested code, like
     `modbus_server.rs`.
   - `granite-fw::modbus`: route non-own unit ids to the RTU task,
     wait for the answer, map timeout to exception 0x0B (gateway target
     failed to respond) and "port off" to 0x0A (gateway path
     unavailable).
   - `hw::can_link`: no STB pin any more on the new rev (a board
     feature or a pin-map flag, like `link-canfd`).
   - `platform::net`: the W5500 in polling mode (no INT pin), on every
     board once the bench test passes, so one image serves both revs.

### Data Flow / Interaction

```
 balancing script                         pod master controller
 (Modbus TCP, unit id = supply 1-6)
        |                                  +-------------------------+
        +---- management VLAN ---- TCP --->| modbus server           |
                                           |  unit 0/FF: own regs    |
                                           |  unit 1-247: gateway ---+--> RTU task (UART1)
                                           +-------------------------+        |
                                                        link ground           | TXD/RXD/DE
                                           ============ isolation =========== U-iso
                                                        ISO_GND (floats)      | A/B
                                                                              v
                                    supply 1 -- supply 2 -- ... -- supply 6 (terminated)
                                    (CB3000 RS-485; common: bus ground or its own, to check)
```

---

## Alternatives Considered

### Keep the bought Modbus TCP to RTU gateway
- **The idea**: the existing plan; a DIN-rail gateway on the management
  switch.
- **Optimizes for**: zero controller changes, available now.
- **Sharpest tradeoff**: one more box per pod to buy, power, mount and
  secure, with its own web UI and default password; another 12 V or
  mains device near the tank.
- **Bets on**: the next controller rev being far away. It is also the
  bridge until that rev exists: buy one gateway for the first pod
  regardless.

### SPI UART bridge (SC16IS740 / SC16IS750 class) on SPI2
- **The idea**: a UART on the shared SPI bus, CS on GPIO8, polled (no
  IRQ pin); it has its own automatic RS-485 RTS control.
- **Optimizes for**: keeping GPIO0's STB and the W5500 interrupt.
- **Sharpest tradeoff**: a third device on the bus that carries
  Ethernet and the plane link, a 64-byte FIFO to poll, one more chip and
  driver to own.
- **Bets on**: the W5500 interrupt and the CAN standby being worth
  more than a simpler RS-485 path. Revive this if polling fails the
  bench test and the 1-wire fallback does too.

### Auto-direction (no DE), as on the module
- **The idea**: copy the 74HC04 one-shot, or a transceiver with built-in
  auto-direction; only TX and RX needed.
- **Optimizes for**: two pins instead of three.
- **Sharpest tradeoff**: baud-dependent timing, no collision detection,
  and the one-shot is fragile across tolerances.
- **Bets on**: one baud rate forever and never a second master on the
  bus.

### Non-isolated transceiver
- **The idea**: a plain 3.3 V RS-485 transceiver on link ground.
- **Optimizes for**: cost and board space.
- **Sharpest tradeoff**: if the CB3000's RS-485 common is its output
  negative, the cable ties link ground to bus ground: exactly what ADR
  0003 decision 14 forbids.
- **Bets on**: the supplies' RS-485 being isolated internally. Even
  then, a 6-supply bus across a pod with mains-side common-mode noise
  argues for isolation.

### Separate isolator + isolated DC/DC module (ISO3082 / CA-IS3082W + B0505S)
- **The idea**: the classic two-part version.
- **Optimizes for**: part availability and price.
- **Sharpest tradeoff**: two parts and a DC/DC module on a 105 x 50
  board; the module is the larger and noisier of the two.
- **Bets on**: none of the single-chip parts being in LCSC stock. This
  is the fallback if that bet comes true.

---

## Consequences

### Positive
- No gateway box per pod; the supplies are reached through a device
  that is already on the network, already allow-listed and already
  monitored.
- The ground boundary holds whatever the supplies do with their RS-485
  common.
- Every controller can be the pod's master; losing one is a config
  change, not a hardware swap.
- The RTU master is the same code the RS-485 "duck" protocol
  (firmware ADR 0001) would need later.

### Negative
- The TCAN1044V cannot be put in standby from firmware any more.
- The W5500 is polled: up to one poll period (10 ms) more latency on
  every received frame, slower incoming TCP (OTA uploads), ~100 SPI
  status reads a second on the bus shared with the CAN controller.
- No spare GPIO left at all; see Context, "the C6 is at its pin limit".
- ~0.1-0.3 W more on a 12 V supply already called tight (the core's
  AUX_12V), even with the port off (the integrated DC/DC runs whenever
  +3V3 is up, unless the part has an enable and it gets a pin; it
  does not here).
- A new board revision: layout, fab, flash and commissioning.

### Risks
- **Supply protocol unknown**: CB3000 register map, baud, parity, and
  whether its RS-485 is isolated. Mitigation: get the map before the
  schematic; the defaults here are guesses.
- **Board space**: SOIC-16W, SM712, jumper, XH connector and the
  barrier keep-out on a full 105 x 50 board. Mitigation: placement
  study first; the board may grow on one edge.
- **EMI** from the integrated DC/DC near the W5500 and the CAN link.
  Mitigation: prefer ISOW1412 (low-emission design); with ADM2587E,
  follow its stitching-capacitance layout note.
- **Write path to the pod's 48 V**: a wrong setpoint through the
  gateway takes down a pod. Mitigation: writes off by default, peer
  allow-list, and a range check on the voltage register in the gateway
  policy once the map is known.

---

## What an Expert Would Ask

**Q: Two controllers configured as master on the same bus. What
happens?**
A: Their frames collide. The transceiver's echo plus ESP-IDF's
collision detection flags it on both; each raises a fault bit and
counts it. Nothing stops the second master automatically: the fix is
configuration. Acceptable because the master is set once per pod at
commissioning and the fault is visible within one poll.

**Q: Is the gateway's latency a problem for the balancing loop?**
A: A 9600-baud read of a few registers is ~20-30 ms on the wire plus
the supply's turnaround. Six supplies polled once a second is a few
percent of the bus. A balancing loop that wants more than a few Hz per
supply needs a faster baud, which the supplies may or may not allow.

**Q: Why not let the controller run the balancing itself instead of
being a dumb gateway?**
A: It may, later. The gateway is the smaller first step and keeps the
balancing logic off the controller while it is still being worked out.
The RTU task is the same in both cases; only its client changes.

**Q: The isolated DC/DC runs with the port off on five of six
controllers. Why pay that?**
A: Because an identical board in every block is worth more than
~0.2 W x 5. If the measured draw makes the core's 12 V marginal, DNP the
transceiver on non-master controllers (a BOM variant) and accept that
failover then means a board swap.

**Q: Termination at the controller assumes it is at one end of the
bus. Is it?**
A: Only if the cable runs controller -> supply 1 -> ... -> supply 6. A
star or a controller in the middle of the chain needs the jumper opened
and a terminator elsewhere. The cabling doc gets the topology when the
supplies' terminals are known.

---

## Implementation Plan

### Decisions you will probably want to tweak

- **W5500 polled to free DE**
  - Choice: GPIO22 from ETH_INT, polling at 10 ms.
  - Alternative: GPIO17 (probes on one pin through the RMT), or
    GPIO15 from DRY_IN4.
  - Cost to change later: low before the schematic; a board rev after.
- **Port on every controller**
  - Choice: populated on all, off by config.
  - Alternative: DNP on five of six (BOM variant).
  - Cost to change later: a BOM edit, any time.
- **Gateway, reads only by default**
  - Choice: Modbus TCP unit 1-247 forwarded, writes opt-in.
  - Alternative: no gateway; a native "supplies" model in the snapshot
    and typed commands through the dispatcher (ADR 0008 style).
  - Cost to change later: firmware only; the RTU task stays.
- **Connector JST-XH 3p**
  - Choice: XH, different from the probes' PH.
  - Alternative: a 3.5 mm pluggable terminal block (common for RS-485,
    takes bare wire).
  - Cost to change later: footprint swap before layout.

### Known unknowns and how the plan absorbs them

- CB3000 RS-485 details. Default: 9600 8N1, isolated port on our side
  regardless. Pivot signal: the map says otherwise; only config changes.
- Single-chip isolated transceiver stock at LCSC. Default: ISOW1412.
  Pivot signal: none of the three in stock; then the two-part
  alternative.
- W5500 polling. Default: 10 ms is fine. Pivot signal: the bench test
  below fails a threshold; then the 1-wire fallback for DE.
- 12 V budget. Default: the port fits. Pivot signal: the bench
  measurement of a controller + port over the core's AUX_12V shows less
  than ~20 % headroom; then DNP on non-masters.

### The mechanical work

- Schematic: new rs485 sheet, STB strap, ETH_INT removed; ERC.
- Layout: placement study, barrier keep-out, In1 / In2 cut-outs; DRC;
  pcbkit flow.
- Firmware: `hw::rs485`, RTU core in granite-core with host tests
  (framing, CRC, gateway policy), gateway route in `modbus.rs`, `rs485`
  config section and setup page fields, a board-rev pin-map switch for
  STB, console `rs485` (counters, a one-shot read).
- Bench: the user's isolated module on a USB-UART as the far end, then
  one CB3000.
- Docs: site book (commissioning: which controller is master, the
  jumper), block-cabling.md (the RS-485 run and its topology).

### Bench test: the W5500 polled (before the schematic)

Runs on today's controller-fd; no hardware change, GPIO22 simply not
used.

- **Build**: granite-fw with a `eth-poll` cargo feature (to add) that
  builds the W5500 driver with `SpiEventSource` polling at
  `poll_period_ms` (10 ms; also try 5 and 20) and does not claim GPIO22.
  The log line at bring-up says which mode runs.
- **Board and network**: granite-b52b8f on the lab switch, the laptop on
  the same switch, no other load. The CAN link connected to a core if
  one is at hand (for the shared-bus check), else without.
- **Baseline first**: the same tests on the current interrupt image,
  same day, same setup.
- **Measurements**, each with the INT image and the poll image:
  1. `ping -c 200 -i 0.2`: avg / max RTT. Expect avg +~5 ms, max +~10.
  2. Setup page cold load (browser dev tools, cache off): total time.
  3. OTA upload of a full image over HTTPS: wall time.
  4. Request bursts, read-only (no commands that could move a node):
     1000 back-to-back Modbus TCP input-register reads (`mbpoll`,
     laptop on the allow-list) and 200 HTTPS GETs of the status page;
     count timeouts and errors.
  5. Flood: `ping -f -s 1400` for 30 s from the laptop; the controller
     stays up, recovers, no watchdog, no stuck receive afterwards.
  6. With a core on the link: CAN frame error and retry counters during
     tests 3 and 5, against the INT baseline.
  7. 24 h soak with the normal MQTT / HTTPS load: no receive stall
     (heartbeat continuous, no `link down` without a cable pull).
- **Pass**: tests 1-3 within 2x the baseline time, 4 has no timeouts
  or errors, 5 and 7 recover with no reboot, 6 shows no rise in CAN
  errors.
  Then polling becomes the default on every board, the schematic frees
  GPIO22, and this ADR's pin plan stands.
- **Fail**: DE goes to GPIO17 (1-wire through the RMT, its own bench
  test), and this section records the numbers that failed.

### Review asks

1. W5500 polled to free DE (four dry inputs kept), as now proposed?
2. Port populated on every controller, or only on one per pod?
3. Gateway writes: opt-in per controller as proposed, or never (reads
   only, setpoints through a typed command)?
4. JST-XH 3p, or a pluggable screw terminal?

---

## Open Questions

**Architecture-changers**
- [ ] CB3000 RS-485: register map, baud / parity, isolated or on the
      output negative? (Decides how critical the isolation is and the
      gateway's range checks.)
- [ ] Does the W5500 bench test pass at 10 ms? (Decides GPIO22 or
      GPIO17 for DE.)
- [ ] Gateway only, or the controller owns the supplies (snapshot,
      MQTT, typed commands)?

**Behavior definers**
- [ ] Bus topology and cable: daisy chain from the controller, cable
      type, where the shield drains (earth at the supply end proposed).
- [ ] What the master does when the supplies stop answering: only
      counters and a fault bit, or an event / alarm on MQTT?
- [ ] Measured 12 V draw of controller + port over AUX_12V.
