# Modbus register map

Generated from the firmware (`firmware/docs/modbus_map.md`, map
version 2). Addresses are zero-based protocol addresses; a client that
counts from 1 (as `mbpoll` does by default) adds one. Enable the server
and its allow-list as described in [Modbus TCP](../commissioning/modbus.md).

Version 2 is the map of the controller with power planes. It is
sparse: the controller registers at the bottom (dry inputs, link, MQTT,
probes, board temperature, input voltage, uptime, firmware, fault word,
map version at input register 14) kept their addresses, the per-node
and per-plane blocks are new, and every address not listed answers
exception 2. That includes the version 1 node registers of the rev C
controller, so a client written for version 1 fails loudly instead of
reading a plausible wrong node. Read input register 14 first.

Notes on the fault word (input register 13):

- Bit 0 is set while a plane the controller had **found** is not
  answering, and clears when that address answers again. A controller
  that has never seen a plane does not set it: there is nothing to
  miss. Input register 15 (a bit per plane that answers) says which
  plane went away.
- Bit 7 is set while no plane answers at all.
- Bit 1 is set while any present node has a fault flag set (offset 10
  of its block).
- Bit 2 needs a probe to be *configured*: a probe found by the boot
  scan and then unplugged does not set it, a ROM id in the `nodes`
  section that stops answering does.
- Bit 3 uses the window `nodes.vin_min_mv`..`nodes.vin_max_mv` (10 V to
  14 V by default, either bound at `0` to disable that side); the
  shipped rule 3 watches the lower bound as well.
- Bit 5 stays set until the section that fell back at boot is written
  again.
- Bit 8 is set while a configured block switch does not answer (three
  failed polls in a row), and bit 9 while a block switch runs a firmware
  the controller was not written against (it is then watched but never
  written) or its MAC is not the one its section names. Both are shared
  by `switch` and `switch2`: set while either has the condition; the
  `switch` event says which.
- Bit 10 is set while the controller holds an unplanned restart nobody
  has acknowledged, and dropped by `POST /api/v1/crash/ack`, the
  console's `crash ack` or a clear. It is the one fault bit that
  reports the controller's own health rather than the frame's, so a PLC
  that watches it learns about a crash loop without reading any JSON.

Input registers 17, 18 and 19 are that record in numbers:
17 unacknowledged unplanned restarts, 18 the total since the counter was
cleared (both saturating at 65535), 19 the reason of the last one -
0 none, 1 panic, 2 task watchdog, 3 interrupt watchdog, 4 brown-out,
5 unknown. A rising 18 with a steady 19 is the same image failing the
same way. The detail behind it (the panic message, the task, the
version that crashed) is in `GET /api/v1/crash` and on the retained
`crash` MQTT topic; Modbus carries the count and the reason only. The
three registers were added to version 2 without moving anything, so the
map version is unchanged.

The plane flags (offset 0 of a plane block) are: bit 0 the plane
answers, bit 1 a sequence runs on one of its slots, bit 2 it holds
events the controller has not read yet, bit 3 it says its intended
state is lost (after a power loss; see
[Controlling nodes](../operation/nodes.md)).

A node's energy (offsets 6..9) is in joules since the plane's first
boot, with the boot count it belongs to, so a reader can tell a reset
counter from a real drop.

Discrete inputs `300 + node - 1` read 1 when the node has a front panel
(PWR, RST and LED cabled) and 0 for a node configured with
`front_panel: false`, whose verbs are the rail alone. They were added
to version 2 without moving anything, so the map version is unchanged.
Command words 9 (`force_button_off`) and 10 (`force_power_off`) were
added the same way.

{{#include ../../../firmware/docs/modbus_map.md:3:}}
