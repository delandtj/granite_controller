# granite

The Granite immersion frame electronics: the 48 V power plane, the
plane-core firmware, the controller and the software shared between them.

granite_controller and granite-plane merged on 2026-10-30. granite-plane
was split from granite_controller on 2026-10-29; its commits were replayed
on top of granite_controller's history, so both histories are here.

## Layout

- controller-fd: the controller with the CAN FD plane link (ADR 0006),
  the live design. tools/fd_build.sh builds it from the rev D board in
  attic/controller-rev-d.
- controller-rev-c: the rev C controller board (relays, expanders, 19 V
  input), kept as demoware. Tag rev-c-demo is the last rev C state of
  the whole repo, firmware included.
- power/pp-48-fd: plane tools and libraries for the CAN FD link
  (ADR 0006). power/pp-48-core-fd, power/pp-48-unit-fd: the chained plane
  (ADR 0005), one core board and identical 2-slot unit boards.
- power/pp-48: the I2C-link plane tools (schematic generator, placement
  and routing scripts), pp.kicad_sym, pp48.pretty, pp48.3dshapes; its
  schematic engine is also used by pm-19v-250w-b, and the attic boards
  use its libraries.
- power/pm-19v-250w, -b, -c: the port module (C is built from B's board). power/pm-bench-carrier: bench
  carrier for one module. power/tools: module mount geometry.
- mech: the mechanical side. mech/frame: the 3D-printed pod frames
  (node, infra and end frame, plane carrier), FreeCAD models and
  freecadcmd generators; mech/pod-layout: the pod layout page;
  mech/halo-clamp: the Strix Halo cooler bridge; mech/assembly: the
  8-port plane assembly. Handoff in docs/handoff-frames.md. Moved in
  from ~/Granite/Hardware on 2026-11-26.
- site: installer / operator manual (mdBook) for the CAN FD generation
  (controller-fd, core-fd, unit-fd). tools/book_single_html.py builds it
  as one self-contained HTML file.
- firmware: Rust workspace. granite-core (no_std: dispatcher, commands,
  plane client, MQTT / HTTP / Modbus surfaces, rules, config,
  crash record), granite-proto (the plane protocol), plane-logic and
  plane-fd (plane core firmware), mcp2518fd (CAN FD driver), granite-sim
  (host simulator), granite-fw (the controller-fd ESP32-C6 binary), web
  (setup page). See firmware/README.md.
- docs: hardware ADRs 0001-0009, plane requirements, module interface,
  controller specs, handoff. Firmware ADRs 0001-0007 in
  firmware/docs/adr.
- attic: superseded designs, kept for reference, not maintained.
  - attic/power/pp-48-2s: the first 2-slot plane (ADR 0001 / 0002).
  - attic/power/pm-19v-200w: the first port module (obsolete since
    2026-10-27, replaced by pm-19v-250w).
  - attic/power/pp-48-rev1: the single-board plane (ADR 0004, tag
    pp48-rev1); uses the libraries in power/pp-48.
  - attic/controller-rev-d: the I2C-link controller (rev D), superseded
    by controller-fd (2026-11-10); still the input board of
    controller-fd/tools/fd_build.sh.
  - attic/power/pp-48-core, attic/power/pp-48-unit: the I2C-link chained
    plane (ADR 0005), superseded by the -fd boards (2026-11-10); still the
    input boards of power/pp-48-fd/tools/fd_layout.sh and the output of
    power/pp-48/tools/gensch.py.
  - attic/firmware/plane-fw, attic/firmware/plane-core-pins.toml: the
    rev D plane binary (I2C link) and its pin map, frozen 2026-11-10;
    builds against firmware/granite-proto and firmware/plane-logic. The
    FD plane binary is firmware/plane-fd (firmware ADR 0005 decision 9).
  Older docs and the handoff name these at their old paths
  (power/pp-48-2s, power/pm-19v-200w, power/pp-48/pp-48.kicad_*,
  controller, power/pp-48-core, power/pp-48-unit).

## Direction

Decided 2026-10-29 and revised since; the ADRs carry the detail.

- Plane core firmware on the STM32G070 (embassy). It owns node
  sequencing (press deadlines, power-cycle, retry / latch policy,
  stagger); the controller does policy, rules and the network.
- The plane link is isolated CAN FD (2026-11-10, hardware ADR 0006,
  firmware ADR 0005), replacing the isolated I2C of rev D: one
  controller serves up to eight planes, plane addresses 0x30-0x37 set
  on the core's SW1. The core reaches its units over I2C through the
  TCA9548A.
- Plane firmware is flashed over SWD on the bench, before the core goes
  into the plane, and later images go the same way. Updating planes from
  the controller over the link is **off** for the G070 cores: the image
  (~54 KB) no longer fits an A/B layout in 128 KB. It stays possible on
  a G0B1 core (256 KB) with a bootloader that does not exist yet.
- One protocol crate (granite-proto) used by the plane firmware, the
  controller and the simulator.
- The controller is controller-fd: no relays, expanders, LED sense or
  19 V input; 12 V from the isolated aux of the first core on the link.
