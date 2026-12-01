# Site network

How a site's router and the blocks' switches fit together so that a
client sees one flat data LAN while the switches and controllers stay
on a management network of their own. Written for the metal provider's
site (a MikroTik RB5009 with the provider on its USB stick), but the
same layout holds for any router with VLAN-aware bridging.

> **Status.** Checked against the controller's switch design
> (`firmware/docs/switch.md` section 6 leaves the uplink's PVID mapping
> to the router on purpose). Not yet built on a real RB5009: treat the
> router side as the target state, not as a tested recipe.

## The layout

Two networks:

| Network | Example | Who is on it | Who may reach it |
|---|---|---|---|
| Management VLAN | VLAN 10, its own subnet | every block switch, every controller | management hosts (the client, operators); never the machines |
| Data VLAN | VLAN 100, the provider's LAN | every machine (node) | the provider, the machines, whatever the provider routes |

**Block switch** (set by the controller from the installer's desired
state; [The block switch](switch.md)):

| Port | Mode | VLANs |
|---|---|---|
| Node ports | access | data VLAN, untagged, so network boot works exactly as on a flat LAN |
| The controller's own port | access | VLAN 1 |
| Uplink (port 9, SFP+, or the port cabled to the router) | trunk | VLAN 1 native (untagged), data VLAN tagged |

The switch has no management VLAN setting: its own web UI answers in
VLAN 1 only. That is why VLAN 1 is the block's management VLAN, why the
controller refuses VLAN 1 on node ports, and why it reports any port
that carries it anyway (`mgmt_exposed`).

**Router** (RouterOS 7, bridge VLAN filtering), on each port that takes
a block's uplink:

- **PVID = the management VLAN** (10): the block's untagged VLAN 1
  traffic enters the router as VLAN 10, and leaves towards the block
  untagged again. VLAN 1 never leaves a block as VLAN 1, and every
  block's switch and controller share one management subnet.
- **The data VLAN tagged** (100), bridged onto the provider's LAN.
- **VLAN 10 has its own interface, subnet and firewall**: management
  hosts reach switches and controllers; the data VLAN does not.

The client (the provider) runs on the router or beside it and needs a
route to the management subnet to reach the controllers' HTTPS API.

## Things that go wrong

- **Switch address collisions.** Every block's VLAN 1 lands in the same
  management subnet, and factory-fresh Sodolas all answer on one
  default address. Give each switch its own address (DHCP reservation
  on VLAN 10, or set per block with the switch's provisioning) **before**
  its uplink goes into the router. Two fresh switches on one router
  answer on the same IP and the controllers cannot tell them apart
  (the controller's `switch.mac` pairing check refuses the wrong one).
- **Locking yourself out.** The provider runs on the router; changing
  the router's bridge VLANs is the classic way to cut the management
  path to it. Make the change in RouterOS **Safe Mode**, enable VLAN
  filtering on the bridge as the last step, and keep a port outside the
  bridge (or the serial console) as a way back.
- **Uplinks.** The RB5009 has 7 x 1G, 1 x 2.5G and 1 x SFP+. Six block
  switches fit with little to spare, each limited to 1G towards the
  rest of the site. A pod with more blocks, or blocks that need more
  than 1G, needs an aggregation switch between the blocks and the
  router; the same PVID rule then applies on that switch's block ports.
- **A fresh or reset block switch** has VLAN 1 on every port, so its
  nodes are on the management VLAN until the controller has applied the
  desired state, and the controller reports `switch_mgmt_exposed`
  until then. Configure a block's switch through its controller before
  the block's machines are powered.

## Open

- **Who configures the router.** Proposal: a step in the provider's
  setup flow (it already drives RouterOS), repeatable per site and per
  added block. The alternative is a one-off by the installer.
- **Where the MQTT broker runs.** Not needed by the provider (HTTP
  only), but the controllers' telemetry, logs and switch counters go
  there, and it must be reachable from the management VLAN. The router
  is a poor home (small ARM box, storage on a USB stick, the device the
  management VLAN protects); a separate box on VLAN 10 or a central
  broker over mycelium are the candidates
  ([MQTT](../commissioning/mqtt.md) for the controller side).
