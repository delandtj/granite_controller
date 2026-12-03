# Controller integration with my_provider_compute_metal: start here

Restart point for the next big documentation job, written 2026-11-29,
updated 2026-12-03. Self-contained; bench history is docs/handoff.md.

## Status (2026-12-01)

Written: the "Integrating" part of the site book, site/src/integrating/
(overview, power-driver, switch, site-network). The three decisions
below are taken. Left: the firmware gaps listed under "Not built yet"
in site/src/integrating/overview.md (one shared API token per fleet,
the /api/v1/switch/* routes, node-to-port binding), the provider-specific page is in
the Granite book (integrating/metal-provider.md), not in the
provider's manual (user, 2026-12-01), the RB5009 layout built
and tested on a real router, and the broker's home.

## RB5009 metal provider: setup started 2026-12-02 (resume here)

Goal (user, 2026-12-02): the Hero integration. Timur is away for a few
days, so the router is prepared ahead of him. The guide is the ebook
"RB5009 -> Granite metal provider" (user's copy:
~/Downloads/Telegram Desktop/rb5009-granite-metal-provider-ebook.html).
The bench MQTT broker and the viewer stay.

Where things are:

- Router: MikroTik (Routerboard MAC 38:32:7a:7b:7d:76), ether1 on the
  bench LAN by DHCP at **192.168.64.132**, link-local
  fe80::3a32:7aff:fe7b:7d76 on the workstation's `public` bridge.
  SSH, WebFig and WinBox (8291) answer. 192.168.88.1 is its LAN side;
  nothing from the workstation is cabled there, so work over ether1.
  Not yet confirmed that it is the RB5009 (model, RouterOS version
  unread).
- Login: `admin` with an empty password is refused. Waiting for the
  password from the user (or a dedicated setup user).
- Controller: granite-b4499b, 192.168.64.137, site bench.
- MQTT: broker on the workstation, 192.168.64.99:8883 TLS + password,
  CA ~/.local/share/granite-mqtt/ca.crt. Logins and passwords are in
  **~/granite-bench-mqtt.txt** (mode 600, not in git). Give other
  clients the `bench` login or a new one, not the controller's.

Next steps:

1. With the login, read only: /system/resource, /system/routerboard,
   /system/package, /system/device-mode, interfaces, bridge (ports,
   VLANs), IP addresses, DHCP, firewall, /ip/service, USB disks.
2. Propose the full command list, apply only after the user's OK, in
   Safe Mode, bridge vlan-filtering last, one port kept outside the
   bridge:
   - RouterOS 7.13 or newer, the container package (ebook 1.1, 1.2);
   - `/system/device-mode/update container=yes`, then the user presses
     the reset button within 5 minutes (1.3);
   - USB stick or SSD, 8 GB or more, plugged in by the user (1.4);
   - LAN off 192.168.88.0/24 (also not 192.168.0.0/24, 10.20.0.0/24);
     proposed 10.30.0.0/24, DHCP on, SSH on (1.5, 1.6);
   - Granite site network (site/src/integrating/site-network.md):
     management VLAN 10 (proposed 10.30.10.0/24, own firewall) as
     PVID on the block-uplink port, data VLAN 100 tagged and bridged
     onto the provider LAN. Which port takes the Sodola uplink: ask;
   - WireGuard `wg-operator`, 10.77.0.5/24, peer
     88.99.147.220:51820 with the hub key from the ebook 2.1, in the LAN
     interface list.
3. Waiting on others: Timur or Kristof run
   `/root/wg-add-router <name> <router pubkey> 5 <lan cidr>` on
   kristof1 (ebook 2.2); then the Cloud Operator page
   (metal.admin.granite.geomind.io, Metal -> Providers -> Add a
   router), the broker settings from the ebook (4), Configure, follow
   idoladc for images, and Timur grants the provider role (6).

## The job

Write the integration contract for software that drives Granite
controllers: their HTTP API, web interface, installation, MQTT topics,
the block switch, and how all of it maps onto the metal provider in
https://forge.ourworld.tf/geomind_code/my_provider_compute_metal (branch
`development`). The provider is the first such client; the contract must
not be written only for it.

## What the provider is (read 2026-11-29)

- Hero repo (`lab build`), Rust crates, docs as hero books
  (`docs/my_provider_compute_metal_manual`, `..._spec`, `booklet.toml`,
  numbered markdown, mermaid).
- Services: `my_provider_compute_metal` on the Hero box on the router's
  USB stick (segment, PDUs, machines, images, network boot, power, scan),
  a minimal variant as a RouterOS container, an administrator on the
  owner's laptop, a user client. It drives RouterOS itself
  (`my_routeros_lib`, `flows/provider_setup.hflow`).
- Power hardware is a PDU kind with a client crate each:
  `my_netio_pdu_lib` (HTTP), `my_racktivity_pdu_lib` (SNMPv3), each with
  a `_test` crate, behind one driver
  (`crates/my_provider_compute_metal_minimal_server/src/metal/pdu.rs`).
  The provider needs only `port_on`, `port_off`, `port_cycle` and
  liveness. Two rules there:
  - cycle is done **in the device** (the outlet comes back by itself),
    so an outlet that feeds the router can never stay dark;
  - credentials are **one profile per PDU kind**, not per unit.
- Model: a plan lists PDUs (name, MAC, address, port, `kind`) and
  machines (name, MAC, address, PDU and outlet). LAN is flat behind the
  MikroTik (`docs/.../11_lan_overlay.md`: mycelium prefix, router
  advertisements, SLAAC).

## Decided (user, 2026-11-29)

1. **The controller owns the block switch.** The provider never writes
   it and sees a flat data LAN; flatness is the router's concern, not
   the controller's.
2. **VLAN layout of a block and the router (RB5009):**
   - Block switch (Sodola SL902), set by the controller's `desired`
     config (firmware/docs/switch.md, ADR 0006): node ports = access
     ports in the provider's data VLAN (untagged, so network boot works
     as on a flat LAN); the controller's own port in VLAN 1; the uplink
     a trunk, VLAN 1 native (untagged) plus the data VLAN tagged. The
     Sodola has no management VLAN setting (its CPU answers in VLAN 1
     only); the controller already refuses VLAN 1 on node ports and
     reports exposure (`switch_mgmt_exposed`).
   - RB5009 (RouterOS 7, bridge VLAN filtering), per block-switch port:
     PVID = the site's management VLAN (e.g. 10), so the Sodola's VLAN 1
     arrives as VLAN 10 and VLAN 1 never leaves the block as VLAN 1; the
     data VLAN (e.g. 100) tagged, bridged onto the provider's LAN. VLAN
     10 gets its own interface / subnet and a firewall: management hosts
     reach switches and controllers, provider machines do not.
   - Verified as possible against the controller's design
     (switch.md section 6 already leaves the PVID mapping to the ToR);
     not yet built on a real RB5009.

## Watch out for (to put in the contract / install guide)

- **Switch IP collisions**: every block's VLAN 1 lands in one
  management VLAN; factory-fresh Sodolas share one default IP, so each
  needs a unique address (DHCP or set per block) before it is uplinked.
- **Lock-out**: the provider runs on the router's Hero box; changing the
  RB5009's bridge VLANs is the classic way to cut yourself off. Use
  RouterOS Safe Mode.
- **Uplinks**: RB5009 has 7 x 1G, 1 x 2.5G, 1 x SFP+. Six block switches
  fit, but with little spare and 1G per block. Decide whether a pod
  needs an aggregation switch.
- **Who configures the RB5009**: proposal: a step in the provider's
  setup flow (it already drives RouterOS), repeatable per site; the
  alternative is a one-off by the installer.

## Open: the MQTT broker (needs a proper home)

Controllers publish state, events, logs and switch counters to an MQTT
broker over TLS (firmware/docs/mqtt.md); the bench uses a temporary
mosquitto on the workstation (docs/handoff.md, "Bench services"). This
is also the feed for the planned anomaly detection (power, controller
logs, switch counters). On a site:

- The RB5009 can be the Hero box (provider on its USB stick), but it is
  a poor home for a broker: small ARM box, storage on a USB stick,
  sitting on the router that the management VLAN design protects, and
  the broker must be reachable from VLAN 10 while the provider lives on
  the data LAN.
- Decide: where the broker runs (a container on the RB5009, a separate
  site box on VLAN 10, or a central broker over mycelium), who runs its
  CA and the controllers' credentials, how the provider and the anomaly
  detection consume it, and what happens to commands queued in the
  persistent session while a broker is down.

## Decided (user, 2026-12-01)

1. `my_granite_pdu_lib` lives in the provider repo, next to the other
   PDU crates.
2. `port_off` is the graceful `off` (escalates per the node's setting;
   with the default `hold_then_cut` it ends with the host off).
3. The provider uses HTTP only; MQTT stays the telemetry path for
   others (dashboards, anomaly detection).

## Proposed shape of the contract

- Lives in this repo, versioned with the firmware: a new "Integrating"
  part of the site book (site/), for software that drives controllers.
  The provider's manual gets a short page that links to it plus the
  crate docs. site/ stays the installer / operator book;
  firmware/docs/mqtt.md and switch.md stay the wire references, linked,
  not repeated.
- Per topic:
  - which interface for what (HTTP v1 commands, MQTT telemetry / events
    / logs, Modbus as an alternative);
  - verb mapping: `port_on` -> `power_on` (or `on` to press a host),
    `port_off` -> decision 2, `port_cycle` -> `cycle` (done by the
    controller and plane, which meets the in-device rule);
  - who owns state: provider outlets vs the controller's boot policy and
    intended-off memory (the controller does what it was last told;
    how a client reads that back);
  - discovery: a fingerprint readable without login (device id, model,
    firmware, node count) for the provider's MAC scan; machine MAC ->
    switch port -> Granite node via the switch's MAC table, so a scan
    can pair machines and outlets without a hand-written plan;
  - auth: HTTPS API token, one profile for all controllers; fleet-key
    provisioning;
  - addressing: a Granite node id is the outlet; machines never see
    planes or slots;
  - errors and timing: acks, `?wait=1`, refusals, retries, idempotence;
  - the switch as read-only telemetry for clients (link, speed,
    counters), and what a client must never touch (VLAN 1, the uplink,
    the controller's port);
  - installation: RB5009 VLAN setup, the broker, controller first setup.
- A test double: granite-sim already simulates controller and planes; a
  small binary serving the real HTTP API on top of it lets the PDU crate
  be tested without hardware, like the provider's Fixture PDU.
