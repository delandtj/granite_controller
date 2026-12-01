# The block switch

Each block has its own switch (a Sodola SL902), and the controller of
the block owns it: it polls it, applies the installer's desired state
(VLANs, port modes) and keeps the switch's management VLAN closed to
the nodes. A client reads what the controller knows about the switch
and never writes to it. The operator's guide to the switch, every
setting and every event, is `firmware/docs/switch.md`; the design is
ADR 0006.

## The rule: read, never write

A client must not:

- send `config_set` / `PUT /api/v1/config/switch` (or `switch2`), or
  any `switch_*` command;
- log in to the switch's own web UI or talk to its address at all.
  The switch keeps its table paging state across sessions, so a second
  client paging its MAC table or web UI corrupts the controller's MAC
  table walk.

What the switch carries is decided at installation: node ports are
access ports in the site's data VLAN, the controller's own port and the
uplink carry the management VLAN (VLAN 1 on the switch), and no node
port ever carries VLAN 1. A client sees a flat data LAN and needs
nothing else from the switch. Changing that layout is an installer's
job, through the controller, with its commit-confirm cycle.

## What a client can read

Two read-only routes carry what a client needs, both switches in one
flat array each (`switch` is 1 or 2):

`GET /api/v1/switch/ports`:

```json
{"ok":true,"switches":[{"switch":1,"reachable":true}],
 "ports":[{"switch":1,"port":1,"enabled":true,"link":true,"speed":"2.5G",
           "vlan_mode":"access","vlan":100,"node":1}]}
```

`GET /api/v1/switch/hosts`:

```json
{"ok":true,"hosts":[{"switch":1,"port":1,"mac":"3C:EC:EF:01:02:03",
                     "vlan":100,"node":1}]}
```

`/switch/ports` is one entry per port the controller has read,
`/switch/hosts` one entry per learned MAC, with the port it sits on;
`vlan` there is the port's VLAN. A switch that is not configured
contributes nothing, so a controller without one answers 200 with
empty arrays; `vlan` and `node` are null when unknown. These are the
preferred read: one request per question and much less to parse than
the whole state snapshot.

The same data is in `GET /api/v1/state` under `switch` (and `switch2`
for a controller that serves two blocks), left out while no switch is
configured, with the switch's own identity and the fault flags next to
it:

```json
"switch":{"reachable":true,"fw":"V200.1.8","uptime_s":5369,
          "mac":"1C:2A:A3:24:26:7E","managed":true,
          "ports":[{"port":1,"enabled":true,"link":true,"speed":"2.5G",
                    "vlan_mode":"access","vlan":100,"node":1,
                    "macs":["3C:EC:EF:01:02:03"]},
                   "..."]}
```

| Field | Use |
|---|---|
| `reachable` | `false` after three failed polls: the rest is the last thing the controller saw. |
| `ports[].link`, `speed` | Is the machine's NIC up, and at what speed: the negotiated speed while the link is up (`10M`, `100M`, `1G`, `2.5G`, `10G`), the configured one (`auto` included) while it is down. |
| `ports[].macs` | The MACs the switch has learned on that port, from the controller's MAC table walk (every 120 s and after a link change). A port can show several: a BMC on a shared NIC plus the boot NIC. |
| `ports[].node` | The node the installer says is cabled to that port (the `node` label in the switch's desired config). |
| `mgmt_exposed` | Present only when a port outside the uplink and the controller's own carries VLAN 1: an installation fault worth showing. |
| `drift`, `mismatch`, `fw_unknown` | Present only when set: the switch differs from its desired state, is not the paired switch, or has a model / firmware this controller only monitors. Show, do not act. |

Port counters (packets, bytes, rates) are published on MQTT only
(`<base>/switch/counters`), not over HTTP.

## Matching machines to outlets

A client that knows a machine by its MAC can place it without a
hand-written plan:

1. find the MAC in `GET /api/v1/switch/hosts` (or in
   `switch.ports[].macs` of the state snapshot): that is the machine's
   switch port. The switch's MACs are upper case with colons, the
   controller's own (`GET /id`) lower case: compare without regard to
   case;
2. that port's `node` is the outlet, the node id to send verbs to.

Step 2 is the installer's label. The controller checks it by itself:
every time it powers a node, the port whose link moves with it (or,
for a NIC that keeps its link while off, the port where a new MAC
appears) is bound to that node. The state snapshot then has
`bound_node` on the port and the same map in `switch.bindings`
(`{node, port, macs, since_ms, by}`); a binding that contradicts the
label puts the port in `switch.node_mismatch`. So: `bound_node` equal
to `node` means the label is proven; a port in `node_mismatch` means
the cabling or the label is wrong, and the client shows both. The two
HTTP routes report the label only; read the proof from
`GET /api/v1/state`.

The metal provider's own commissioning scan is a second, independent
proof: it cycles one outlet at a time and takes the machine that then
fetches its network boot as the machine on that outlet. Use
`port_cycle` for the scan (one request, done in the device) rather
than an `off` / `on` pair, which takes minutes per outlet. A scan that
cycles one outlet at a time is also exactly what lets the controller
bind each port.

Limits:

- A binding needs one node action at a time: a staggered `on_all` over
  a whole frame binds nothing. A node that has never been powered by
  the controller since its last restart has no binding yet.
- A MAC appears only after the machine has sent a frame and the next
  MAC walk has run, so a freshly powered machine can take up to two
  minutes to show.
