# Overview and order of work

Commissioning follows the system's own bring-up order, and it is split
in two by one event: sealing the tank. Everything that needs a USB
port, an SWD probe or a DIP switch happens before; everything after is
done over the network.

## The order

| Step | Where | Chapter |
|---|---|---|
| 1. Flash every plane core with the plane firmware (plane-fd built from master after 2026-11-26) | bench, SWD | [Flash a plane core over SWD](flash-core.md) |
| 2. Assemble the planes, set their addresses, make and fit the ribbons, terminate the link, connect power and nodes | frame, bus off | [Assembling and cabling planes](planes.md) |
| 3. Flash the controller firmware, record MAC and recovery token | bench, USB | [Flash and first boot](first-boot.md) |
| 4. Connect Ethernet and power, find the controller, set the admin password | bench or frame, network | [First setup](first-setup.md) |
| 5. Fix the network configuration (DHCP reservation or static) | network | [Network configuration](network.md) |
| 6. Check every plane is found, verify every node's power and LED sense, set names and boot policy, cable and name the probes | frame, network | [Nodes and boot policy](nodes.md) |
| 7. Connect the broker | network | [MQTT](mqtt.md) |
| 8. Enable Modbus if a master needs it | network | [Modbus TCP](modbus.md) |
| 9. Enable the rules you want to run without the network | network | [Rules](rules.md) |
| 10. Verify, export the configuration, seal | frame | [Checklist before sealing](before-sealing.md) |

Steps 1 and 2 (cores, then planes) and step 3 (the controller) are
independent and can run in parallel. A core goes into a plane only
once it is flashed: a powered core without working firmware leaves
every slot of its plane latched off. Steps 5 to 9
can be done in any order and repeated; the configuration lives in flash
on the controller and survives reboots and firmware updates. The plane
addresses live on the planes' DIP switches and nowhere else.

## What protects you from mistakes

- **A running node stays on.** A plane core that crashes, hangs or
  resets, a missing controller or a pulled link ribbon never cuts a
  node that is running. The overvoltage cut, the slot and unit current
  limits and the module's own limit all work without any firmware.
- **But a plane needs its core's firmware to come up.** Every time a
  unit gets power, the port modules' start-up sets each slot's latch,
  and the plane core firmware clears it. After a bus power-up behind a
  core with no firmware, or a crashed one, every slot stays latched off
  (`ov_latched`) until the firmware runs. A separated chain joint takes
  the core's 3.3 V away from the units behind it: their slots stay on,
  but with no control and no overvoltage cut.
- **Nothing moves a node on its own.** A controller reboot, a crash or
  a firmware update never changes node power: OFF is held by the plane,
  not the controller, and no boot policy runs for a controller restart.
  The only exceptions are a rule you enabled and the per-node boot
  policy on a *plane* boot.
- **Presses end on their own.** A plane can press a node's button only
  while its core keeps the press enable line alive; a core that hangs
  or resets releases every button within about a second.
- **Network changes are commit-confirmed.** A new address is applied
  live but not saved until you confirm it through the new path within
  the confirm window (default 5 minutes). No confirm, and the board
  reboots into the old settings. MQTT and security changes are staged
  the same way and are also applied live, but reverting them needs no
  reboot: the stored section simply comes back. A new device
  certificate is the exception - the HTTPS server only picks one up at
  start-up.
- **Controller firmware updates roll back.** A new image has 10 minutes
  to get an IP and reach you (broker connected or an authenticated
  HTTPS request). If it cannot, the bootloader returns to the previous
  image - the update never overwrote it, so it is still the last image
  that proved itself. A controller whose planes do not answer can still
  take an update, as long as it has power (12 V on the link ribbon, or
  USB on the bench).
- **Factory reset works without the password.** The per-device recovery
  token, or a fleet key you hold, resets a controller over the network.
  Both only work if you recorded the token or installed the key before
  sealing.

## Tools you will use

- A browser for the setup page at `https://granite-xxxxxx.local/` or
  `https://<ip>/`.
- `curl` or any HTTP client for the same API, with a bearer token.
- `mosquitto_sub` and `mosquitto_pub` or your broker's tools for MQTT.
- `espflash` and a serial terminal (`picocom`, `screen`, or
  `espflash monitor`) on the bench.
- An ST-LINK SWD probe with a 10-pin 1.27 mm SWD ribbon or a
  Tag-Connect TC2030-CTX-NL cable, and a 10-pin breakout (Adafruit
  2743), for the plane cores' firmware; see
  [Flash a plane core over SWD](flash-core.md).
- A multimeter, an IDC press plier for the ribbons (a parallel press,
  for example Duratool D03028), a crimp plier for JST GH (1.25 mm) and,
  for the probe, dry-contact and sensor cables, JST PH (2.0 mm) (for
  example Engineer PA-09), and a screwdriver for the M2 module screws
  and the node terminals. An IDC plier cannot crimp, and a crimp plier
  cannot press IDC.
- `granite-sim` from the firmware tree: the fleet key generator, the
  recovery tool and a full simulator of the controller with simulated
  planes, for trying the page and the API without hardware.
