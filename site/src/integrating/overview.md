# Integrating: overview

This part is for software that drives Granite controllers: a bare-metal
provider, an inventory tool, a script. The first such client is the
metal provider (`my_provider_compute_metal`, which treats a controller
as a PDU); nothing here is written only for it. The installer and
operator chapters stay where they are; this part links to them and to
the reference instead of repeating them.

## The model in one paragraph

A controller is a PDU with up to 64 outlets. An outlet is a **node id**
`1`..`64`; a client never sees planes, units or slots and never needs
to. The controller owns everything below the node id (the planes, the
rails, the front-panel buttons, the block switch); the client asks for
an outcome (`on`, `off`, `cycle`) and the controller and its planes run
the whole sequence themselves. The block switch is the controller's
too: a client may read it and must never write it.

## Which interface for what

| Need | Interface | Notes |
|---|---|---|
| Power a node on, off, cycle | HTTP API v1 | [Driving power](power-driver.md) |
| Node state, telemetry, job outcomes | HTTP API v1 (`GET /api/v1/state`, `/api/v1/nodes`) | polled |
| Block switch: links, speeds, MACs per port | HTTP API v1 (`state.switch`) | [The block switch](switch.md) |
| Liveness, identity, fingerprint | `GET /id`, no login | below |
| Events, logs, switch counter rates | MQTT | not used by the metal provider |
| Building management systems | Modbus TCP | [Modbus register map](../reference/modbus-map.md) |

The metal provider uses **HTTP only**. Commands are request / reply, no
broker is needed and nothing a client depends on rides on MQTT
delivery. MQTT remains the controller's telemetry path for whoever
listens (dashboards, anomaly detection); where a site's broker runs is
an installation question, not part of this contract.

## Where the code lives

- The controller side is this repository: firmware, this book, the
  simulator.
- The provider's driver, `my_granite_pdu_lib`, lives in the provider's
  repository next to `my_netio_pdu_lib` and `my_racktivity_pdu_lib`,
  with a `_test` crate of its own, behind the provider's one PDU driver
  as kind `granite`. It is written against this part of the book.
- The provider's manual gets a short page that links here.

## Connecting

- **Address.** The controller's own address on the management VLAN
  ([Site network](site-network.md)). Its mDNS name is
  `<device id>.local`, for example `granite-37adc7.local`.
- **TLS.** HTTPS on 443 with the controller's own self-signed
  certificate. Port 80 serves only `/id` and a redirect. Pin the
  certificate: read `cert_sha256` from `GET /id` when the controller is
  added to the client's plan, store it with the controller's entry, and
  refuse a connection whose certificate hash differs. A certificate
  replaced on purpose (`PUT /api/v1/security/cert`) changes the hash at
  the controller's next reboot; the client re-pins by the same step it
  used to add the controller.
- **Authentication.** `Authorization: Bearer <token>` on every
  `/api/v1` request. A token is created on the controller
  (`POST /api/v1/security/tokens`), shown once and stored hashed.
  See "Not built yet" for the one-token-per-fleet rule.
- **Bodies.** JSON in and out; every reply object carries `"v":1`.

### Identity and fingerprint: `GET /id`

No login, also on plain HTTP. Use it for liveness and to recognise a
Granite controller in a scan:

```json
{"device":"granite-37adc7","mac":"7c:df:a1:37:ad:c7","fw":"0.1.0",
 "cert_sha256":"..","nonce":"..","password_set":true,"uptime_s":4242,
 "ota":{"running":"ota_0","state":"valid","pending_verify":false},
 "modbus_map_version":2,"v":1}
```

| Field | Use |
|---|---|
| `device` | The controller's id: `granite-` plus the last three bytes of its MAC unless provisioning set another. It is also the MQTT topic segment and the mDNS name. |
| `mac` | Its Ethernet MAC, lower case with colons: what the router's DHCP lease and host table show. |
| `fw` | Firmware version. |
| `cert_sha256` | The certificate to pin. |
| `password_set` | `false` on a controller nobody has set up: every authenticated route answers 403 until it is. |
| `uptime_s` | A value lower than the last one read means the controller rebooted; see "Controller reboots" in [Driving power](power-driver.md). |
| `v` | Protocol version of this API. A client checks it and refuses anything but `1`. |

A host that answers `/id` with these fields is a Granite controller;
how many nodes it has is in `GET /api/v1/nodes`, behind the token.

## Versioning

The API is `/api/v1`. Within v1 fields are added, never renamed or
removed without a note in this book; a client ignores fields it does
not know and must not depend on the order of keys or of array entries
(select nodes by `node`, never by position). Firmware notes in the
operator chapters ("from master after 2026-11-29") say from which build
a behaviour holds.

## Testing without hardware

The simulator serves the real HTTP API, with the real routes, the real
authentication and the real command dispatch, over simulated planes:

```sh
cd firmware
cargo run -p granite-sim -- serve --scenario granite-sim/scenarios/two-planes.toml
# https://127.0.0.1:8443, self-signed
```

`two-planes.toml` puts two planes of nodes on the link,
`hot-and-hung.toml` has a node that ignores its power button, and
`crashed.toml` a controller with a crash record. A `_test` crate for
the driver runs against it the way the provider's fixture PDU is used
for the other kinds: set a password, create a token, then drive nodes
(the walkthrough at the end of the [HTTP API](../reference/http-api.md)
reference is the sequence).

## Not built yet

What this contract needs from the controller that the firmware does not
do today. Until each is built the workaround applies.

| Gap | Today | Planned |
|---|---|---|
| One API token for every controller (one credential profile per PDU kind) | Tokens are generated by each controller; a client cannot install a value of its own, so each controller has its own token. Workaround: the installer creates a token named after the client on each controller and the client keeps them per controller. | A way to install a client-chosen token (or a fleet-signed one) on each controller, so the profile holds one secret. |
| Switch port endpoints `GET /api/v1/switch/hosts` and `/ports` (ADR 0006 component 23) | The same data is in `GET /api/v1/state` under `switch` and `switch2`. | Dedicated routes. |
| Node-to-port binding from power actions (ADR 0006 component 22) | The `node` label on a switch port is the installer's own statement in the switch's `desired` config. | The controller binds a port to a node from link edges around its own power actions. |
| Switch counter rates over HTTP | MQTT only (`<base>/switch/counters`). | Not planned for the provider; anomaly detection reads MQTT. |
