# Checklist before sealing

Go through this with the controller and the planes in their final
positions, cabled, on the 48 V bus, and the lid still open. Every item
is something you cannot fix from the network afterwards, or something
that is much cheaper to find now.

## Recorded

- [ ] MAC address and device id of the controller.
- [ ] Recovery token, stored with the MAC (console `recovery-token`
      prints it again while USB is still available).
- [ ] Admin password in your password store.
- [ ] HTTPS certificate fingerprint, if you pin it in scripts.
- [ ] Which frame, which pod, which switch port the controller is on.
- [ ] Per plane: its address (SW1), its position in the frame, how
      many units it has, which controller's link it is on, and which
      unit carries the termination caps.
- [ ] Per node: its number and the motherboard it powers.
- [ ] A configuration export (Maintenance page or
      `GET /api/v1/config/export`). It contains no secrets; keep the
      MQTT password and API tokens with the admin password.

## Hardware verified

- [ ] Controller runs from the first core's 12 V alone (over the link
      ribbon, USB unplugged), and `vin_v` reads about 12 V while it
      runs (see
      [Connections](../planning/connections.md#plane-link-and-power-j15)).
- [ ] `link` on the console (or the status) shows the CAN link up,
      the error counters near zero and no bus-off.
- [ ] Link LED on, `net` shows the expected address and mode.
- [ ] Every plane is found at its address, with the number of units
      you fitted, and no address collision is reported.
- [ ] Every unit plugged fully into its neighbour and held on the
      carrier's pin standoffs with every clip snapped over the board
      edge, the core ribbons seated and dressed; every unit reports
      its input voltage.
- [ ] Two jumper caps on JP301 of the last unit, none elsewhere.
- [ ] Every module screwed down with lock washers and reported present.
- [ ] Every node number matches the motherboard you expect: power each
      node off and on in turn from the Status page and watch which one
      reacts.
- [ ] Every node with a front-panel cable: its power LED reading
      matches reality, on and off, and `reset` visibly restarts it
      while running.
- [ ] Every node without one is set to `front_panel: false`, and
      comes up by itself from its BIOS when its rail is switched on.
- [ ] Every probe appears in the probe table with a sensible reading
      and has a name.
- [ ] Dry contacts read closed when their float or switch is operated.
- [ ] After a full power cycle of the bus (supplies off, then on), every
      slot with a module comes back on: no node reads `tripped` and
      no unit `unit_hot_swap_latched_off`. Check again a few minutes
      later.
- [ ] No fault shown for any plane, unit or node, or only the MQTT one
      while MQTT is still being set up.
- [ ] Bus ground and controller ground are still separate: nothing in
      the tank connects the controller, the Ethernet shield or a probe
      to the bus.

## Configuration verified

- [ ] Network: DHCP reservation in place, or static address confirmed
      and the dead-man left enabled.
- [ ] Rebooting the controller (Maintenance page) moved no node.
- [ ] MQTT confirmed, controller rebooted, connected (Status page box,
      retained `status` on the broker), and a command round-trips with
      an ack.
- [ ] Modbus enabled only if needed, with a tight allow-list, and
      readable from the master.
- [ ] Rules reviewed; the leak and over-temperature rules enabled with
      thresholds for your fluid and your probe placement.
- [ ] Fleet recovery key installed, or a deliberate decision not to.
- [ ] An API token created for your automation; the password is not
      embedded in scripts.

## Firmware verified

- [ ] Controller: running image is the `link-canfd` release you
      intend, `ota_0` holds it, nothing is `pending_verify`.
- [ ] Planes: every core runs the plane firmware release you intend,
      `plane-fd` built from master after 2026-11-29 at least (needed
      for FD batch 2 units, see
      [Flash a plane core over SWD](flash-core.md)). Plane cores are
      flashed over SWD only and are not updated over the link, so after
      sealing a plane keeps the image it has until its core is lifted
      out.
- [ ] Controller: on an FD batch 2 controller, `granite-fw` built from
      master after 2026-11-29 (it reads the TMP75 board sensor).
- [ ] Optional but strongly advised once per site: push a controller
      update over the air and watch it validate, then push a
      deliberately broken image and watch the board come back on the
      previous one. See [Firmware updates](../operation/firmware-updates.md).

## Physical

- [ ] No adhesive label on any board; identification is on the frame
      or cable tags outside the fluid.
- [ ] Cables are PVC-free and either solid-conductor or potted at the
      gland.
- [ ] Nothing is plugged into the controller's USB-C port or a plane
      core's SWD connector.
- [ ] The controller's antenna edge and RJ45 opening are not pressed
      against metal.
- [ ] The bus can be switched off at its supplies, outside the fluid,
      and the supplies are labelled with the planes they feed. There is
      no fuse or breaker per block (decided 2026-12-01).

When the lid closes, the paths into the system are HTTPS on 443, MQTT
through the broker, Modbus if enabled, and `POST /recover`, all on the
controller. The planes are reached only through it.
