<div class="board-hero">

# Granite controller

<p class="board-legend"><span>FD</span><span>105 x 50 mm</span><span>4 layers</span><span>ESP32-C6 + W5500</span><span>runs submerged</span></p>

</div>

Granite is the electronics of an immersion-cooled frame of motherboards
(nodes). It is two kinds of board:

- **Power planes.** A plane takes the frame's 48 V bus and turns it into
  one switched, protected and metered 19 V rail per node, through a port
  module (PM-19V-250W-B) screwed onto each slot. The same plane presses
  each node's power and reset buttons and reads its power LED. A plane
  is one **core board** (microcontroller, isolated CAN FD link,
  isolated 12 V for the link) and one to four identical **unit boards**
  of two slots each: 2, 4, 6 or 8 nodes per plane. The units plug into
  each other in a row; the core reaches unit 1 over two short ribbon
  cables.
- **The controller.** One controller serves up to eight planes over an
  isolated CAN FD link. It measures fluid temperatures with DS18B20
  probes, watches up to four dry contacts (leak float, lid switch), and
  reports all of it, nodes included, over Ethernet. Its one cable to the
  planes, a 6-way ribbon, carries the link and a 12 V supply line
  (AUX_12V) that the plane cores feed from their isolated side, never
  from the 48 V bus. The first core on the link (the one the ribbon
  plugs into) powers the controller; see
  [Connections](planning/connections.md#plane-link-and-power-j15).

From the outside a block needs the 48 V bus (protected by the fuses at
its supplies, outside the fluid; there is no fuse or breaker per
block), an uplink for its node switch and one Ethernet cable for
the controller. Northbound the controller offers
three interfaces, all served by the same command core so they behave
identically:

- an HTTPS setup page and JSON API on port 443,
- an MQTT client that publishes state and accepts commands (off by
  default),
- a Modbus TCP server with a fixed register map (off by default).

All boards are designed to run fully submerged in dielectric fluid.
Once the tank is closed there is no USB port, no switch and no LED you
can rely on, so everything about commissioning is organised around one
rule: **configure, verify and record before you seal**, and keep the
network path recoverable afterwards.

This manual describes the CAN FD generation: controller-fd, the core-fd
and unit-fd plane boards and the PM-19V-250W-B port module. The first
run uses the -B module only; rev A (PM-19V-250W) is not used. A frame is built of blocks: one block is 8 nodes,
one plane (a core and four units), one block network switch and one
controller. The rev C controller (relays and LED sense on the
controller, eight node connectors, 19 V input) is kept as demoware; its
manual is in the repository at tag `rev-c-demo`. Rev D (an isolated I2C
link over JST PH cables) was never built and is not covered here.

## Who this site is for

- **Installers** planning a frame: what to cable, which network and
  power provisions to make, how to assemble and address the planes, and
  in what order to bring everything up. Start with
  [What you need](planning/what-you-need.md).
- **Operators** running frames: controlling nodes, reading state,
  integrating with MQTT or a Modbus master, updating
  firmware and recovering a board. Start with
  [Controlling nodes](operation/nodes.md).
- **Developers** building the firmware: the
  [Reference](reference/building.md) section, then the firmware README
  and the architecture decision records in the repository.

## Hardware at a glance

| Item | Controller (controller-fd) |
|---|---|
| MCU | ESP32-C6-WROOM-1 (RISC-V), radio off |
| Network | 10/100 Ethernet, WIZnet W5500, RJ45 magjack |
| Power | 12 V (AUX_12V) over the plane link ribbon, fed by the isolated side of the plane cores (diode OR-ed on the cores), the first core on the link carries it, see [Connections](planning/connections.md#plane-link-and-power-j15). USB-C on the bench |
| Plane link | J15, keyed 2x3 2.54 mm box header, CAN FD (500 kbit/s, 2 Mbit/s data phase), isolated on each plane core, up to 8 planes (addresses 0x30-0x37) |
| Probes | 4 x JST PH 3p DS18B20 connectors on one 1-wire bus |
| Inputs | 4 dry contacts (JST PH 5p), 12 V input sense, board temperature |
| Sensor port | J9, JST PH 4p in Qwiic order (I2C) |
| Service | USB-C: console, flashing, bench power; used out of the fluid only |
| Board | 105 x 50 mm, 4 layers, four M3 mounting holes |

| Item | Power plane |
|---|---|
| Bus | 48-60 V DC nominal (SELV); units and slots on above 41.3 V (FD batch 1) or 38.0 V (FD batch 2), off above 64.6 V |
| Boards | 1 core board + 1-4 unit boards, 2 slots per unit. Units plug into each other in a row (2x7 chain and 2x3 link, 2.54 mm pin header into socket, no cable); the core reaches unit 1 over two ribbons |
| Core | STM32G070 MCU with an MCP2518FD CAN FD controller, ISO1044 isolated transceiver, I2C mux for the units, isolated 12 V onto the link, XT30 48 V input, 3-way DIP switch for the plane address |
| Unit | XT60 48 V input with its own hot-swap (auto-retry, about 18 A; the plane core latches a faulted unit off), two slots |
| Slot | hot-swap front end with a slot latch (module overvoltage, power limit, power-good loss) and a V / I / P monitor (INA237 on batch 1 units, INA228 on batch 2), port module PM-19V-250W-B (19 V, 250 W), node power screw terminal, front-panel JST GH 4p (PWR, RST, power LED) |
| Default | slot ON in hardware, but the module's start-up sets the slot latch at every power-up, and only the plane core firmware clears it: a plane needs a core with working firmware to come up. A core or controller that fails later never cuts a running node |

## Status of the hardware, the firmware and this site

At the time of writing (late November 2026) the first batch of the CAN
FD generation (FD batch 1) is on the bench: a controller-fd and a
core-fd run the CAN FD link, and unit-fd boards with PM-19V-250W-B
modules switch and meter their slots at 48 V. A second batch (FD
batch 2) is on order: controllers, cores and units for two pods, and
-B modules for one pod. The second pod's modules will be a later
module revision, not designed yet and not covered here. The block
cabling (ribbons, node cables) is drawn but not yet built; where a page
depends on something still open, it says so.

The controller firmware runs the node model (nodes on planes) and the
CAN FD link driver, on the bench against a real plane and on the host
against simulated planes. The plane core firmware (`plane-fd`,
STM32G070 with the MCP2518FD) is flashed over SWD, and only over SWD:
the core stays an STM32G070, and the core variant that would take
updates from the controller over the link is not made. A plane in the
fluid keeps the image it was sealed with. A powered core without
working firmware leaves every slot of its plane latched off after a
power-up, presses nothing and reports nothing to the controller.

### FD batch 1 and FD batch 2

Batch 2 replaced some parts that were out of stock. The copper is the
same, the behaviour differs in a few numbers:

| | FD batch 1 | FD batch 2 |
|---|---|---|
| Unit input and slot UVLO, on / off | 41.3 / 38.3 V | 38.0 / 35.0 V |
| Slot insertion delay (slot fault time) | 160 ms (10.4 ms) | about 73 ms (about 4.7 ms) |
| Slot pass FET Q1 / Q51 | BSC070N10NS5 | CSD19532Q5B |
| Current monitors U2 / U52 / U208 | INA237 | INA228 |
| Controller board temperature sensor U5 | TMP1075 | TMP75 |
| Minimum firmware | any | plane-fd built from master after 2026-11-29 on **every** core that drives a batch 2 unit; granite-fw from master after 2026-11-29 on a batch 2 controller |

The boards carry no batch marking and the firmware does not report the
monitor type, so keep the batches apart when they arrive and tag them
(tie-on tags, no adhesive labels). An older plane image reads an INA228
with the wrong scaling: wrong volts, amps and watts, and a wrong power
limit. The -B module adds its own input UVLO, on at 38.5 V and off at
35.2 V.

Should a page describe behaviour the firmware stores but does not act
on yet, it says so in a **Current firmware** note; treat such notes as
the to-do list for the first bring-up.

## Conventions

A node is a slot on a plane. Its number is fixed by the plane's address
(set with the DIP switch SW1 on the core board) and the slot's position
along the chain:

    node = 8 x (plane address - 0x30) + slot + 1

Slots are numbered 0 to 7 from the core outwards: unit 1 (the one on the
core's ribbons) holds slots 0 and 1, unit 4 holds slots 6 and 7, and on
every unit slot A (the core side) comes before slot B. So the plane at
0x30 carries nodes 1 to 8, the plane at 0x31 nodes 9 to 16, up to 57
to 64 at 0x37. Node numbers are the same everywhere a human reads them:
in the setup page, in MQTT targets and in Modbus register names. See
[Assembling and cabling planes](commissioning/planes.md).

Planes and units are numbered from 0 in commands and the API: the plane
at address 0x30 is `plane0`, the one at 0x37 `plane7`, and unit 1 of
this manual (the one on the core's ribbons) is `planeN.unit0`, unit 4
is `planeN.unit3`.

The device id is `granite-` followed by the last six hex digits of the
Ethernet MAC address, for example `granite-37adc7`. It is the hostname,
the mDNS name, the default MQTT client id and the certificate name.
