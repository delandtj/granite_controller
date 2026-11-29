# Configuration

The configuration is one JSON document with a `schema_version` (1) and
eight sections. `GET /api/v1/config` returns it, `PUT /api/v1/config` or
`POST /api/v1/config/import` loads it, and each section is also
addressable on its own at `/api/v1/config/<section>`. Secrets (admin
password hash, API tokens, MQTT password and client key, device key,
recovery token, block switch passwords) are stored separately and never
exported.

The six sections below are the controller itself. The other two,
`switch` and `switch2`, are the block switch of a block and, on a
controller that serves two blocks, of the second one; both are off by
default and their keys are in the firmware guide
`firmware/docs/switch.md` (sections 4 and 12).

Fields missing from a document or a section take their defaults. A
section that fails to parse at boot falls back to its defaults alone
and logs a `config`/`fallback` event; the other sections are
unaffected.

Sections `net`, `mqtt`, `sec`, `switch` and `switch2` can cut you off,
so writing them **stages** the change until
`POST /api/v1/config/confirm`. They are all applied live during the
confirm window: `net` on the interface, `mqtt` by rebuilding the broker
session, `sec.modbus` by rebinding the listener, and a switch section on
the switch itself without saving it to the switch's flash. Without a
confirm, `net` reverts with a reboot, `mqtt` and `sec` revert in place
within about 5 s of the window passing, and a switch change is undone
on the switch. The one change that does need a reboot is a new device
certificate, which the HTTPS server can only pick up at start-up.
Sections `nodes`, `rules` and `sys` are saved directly.

## `net`

| Field | Type | Default | Meaning |
|---|---|---|---|
| `ip_mode` | `dhcp` or `static` | `dhcp` | AutoIP is added after 30 s without DHCP. |
| `address` | CIDR string | `""` | Required for static. |
| `gateway` | string | `""` | |
| `dns` | string[] | `[]` | |
| `hostname` | string | `""` | Empty = `granite-<mac6>`. |
| `mdns` | bool | `true` | |
| `vlan` | 1..4094 or null | null | Not implemented in the current firmware. |
| `sntp` | string | `""` | Empty = DHCP option 42. |
| `t_confirm_s` | seconds | 300 | Confirm window for staged changes (UI: 30..3600). |
| `t_deadman_s` | seconds | 3600 | Static dead-man (gateway ping only); 0 = off. |

## `mqtt`

| Field | Type | Default | Meaning |
|---|---|---|---|
| `enabled` | bool | `false` | `host` required when true. |
| `host` | string | `""` | |
| `port` | u16 | 8883 | |
| `tls` | bool | `true` | |
| `ca_pem` | string | `""` | Broker CA. |
| `username` | string | `""` | Password via `/api/v1/security/mqtt-credentials`. |
| `client_id` | string | `""` | Empty = `granite-<mac6>`. |
| `site` | string | `default` | Second topic level. |
| `topic_root` | string | `granite` | First topic level. |
| `qos` | 0..2 | 1 | |
| `keepalive_s` | seconds | 30 | UI: 5..600. |
| `t_state_s` | seconds | 60 | Retained state republish interval. |
| `auto_confirm_on_connect` | bool | `false` | A session with the staged broker confirms the `mqtt` section by itself. |

Topic base: `<topic_root>/<site>/<device_id>`.

## `nodes`

| Field | Type | Default | Meaning |
|---|---|---|---|
| `nodes` | NodeSettings[] | `[]` | Per-node settings, keyed by node id (1..64). A node without an entry uses the defaults; entries are kept while a node is not present. |
| `plane_update` | `manual` or `auto` | `manual` | Plane firmware update policy over the link. No effect yet: cores are flashed over SWD on the bench. |
| `probes` | `{rom, name}`[] | `[]` | Up to 8; `rom` is 16 hex digits. |
| `t_probe_s` | seconds | 10 | Probe read period. `0` means 10. |
| `vin_trim` | float | 1.0 | Multiplier on the measured controller input voltage. |
| `vin_min_mv` | mV | 10000 | Lower bound of the input voltage window; `0` = unchecked. |
| `vin_max_mv` | mV | 14000 | Upper bound; `0` = unchecked, at most 36000. |
| `host_detect_w` | W | 3.0 | Slot power at or above which a dark host LED means `host: off` instead of `host: unknown`. `0` = the LED decides alone (the old behaviour). 0..50. |
| `host_running_w` | W | 15.0 | Slot power above which `off` takes a dark host that kept its rail to be running anyway, and cuts the rail. `0` = the check is off. 0..250. It belongs above a host's standby draw plus the module's own idle loss (about 2 W) and below the lightest running host. Applies only with escalation `hold_then_cut`. See [Controlling nodes](../operation/nodes.md). |

The node id is not configured: it is `8 x (plane address - 0x30) +
slot + 1`, fixed by the plane's address straps and the slot. See
[Nodes and boot policy](../commissioning/nodes.md).

NodeSettings:

| Field | Values | Default | Meaning |
|---|---|---|---|
| `node` | 1..64 | | The key. An entry outside 1..64 is dropped. |
| `name` | string | `node<N>` | Empty (or left out) means the default. |
| `boot_policy` | `leave`, `on`, `off` | `leave` | Sent once per **plane** boot, never because the controller itself restarted. |
| `led_sense` | bool | `true` | `false`: `on`, `cycle` and `on_all` do not wait for the host LED. |
| `front_panel` | bool | `true` | `false`: no PWR / RST / LED is cabled. `on` is the rail on, `off` and `force_off` cut it, `cycle` is rail off, 5 s, rail on as one job (the cuts are reported as a hard cut), `reset`, `press` and `force_button_off` are refused, `host` stays `unknown`, the LED cross-check faults are not reported, and `led_sense` is ignored. |
| `t_soft_off_s` | seconds | 120 | How long `off` waits for the host before it escalates. `0` means 120; above 3600 is clamped to 3600. |
| `escalation` | `none`, `hold`, `hold_then_cut` | `hold_then_cut` | How far `off` and `force_off` go when the host stays lit. |

There are no per-node press timings any more: the plane runs the
sequences with its own constants (15 s LED wait for `on`, 300 ms short
press, 5 s hold, 5 s off time in `cycle`, 2 s stagger in `on_all`). The
rev C fields `order` and `timings`, and `sense` in a node entry, are
ignored when a document carrying them is imported.

## `rules`

`rules`: array of up to 16 rule objects, unique ids 1..255. The rule
fields are described in [Rules](../commissioning/rules.md). Default:
the three disabled example rules (read the warning there before
enabling them).

## `sec`

| Field | Type | Default | Meaning |
|---|---|---|---|
| `admin_password_set` | bool | `false` | False forces first-setup mode. |
| `session_hours` | hours | 12 | |
| `max_login_fails` | count | 5 | 0 disables the lockout. |
| `lockout_s` | seconds | 60 | |
| `modbus` | object | | See below. |
| `id_on_plain_http` | bool | `true` | Serve `/id` on port 80. |
| `fleet_recovery_pubkey_pem` | string | `""` | Public key only. |
| `device_cert_pem` | string | `""` | The HTTPS certificate; its key is a secret. |

`sec.modbus`:

| Field | Type | Default | Meaning |
|---|---|---|---|
| `enabled` | bool | `false` | |
| `port` | u16 | 502 | |
| `unit_id` | 1..247 | 1 | The range is held by the setup page only; the validation below does not check it. |
| `max_conn` | 1..8 | 4 | The same. |
| `allow` | string[] | `[]` | Addresses or CIDRs; required when enabled. |

## `sys`

| Field | Type | Default | Meaning |
|---|---|---|---|
| `device_id` | string | `""` | Empty = `granite-<mac6>`. |
| `log_level` | `error`, `warn`, `info`, `debug`, `trace` | `warn` | Level published on the `log` topic. Takes effect as soon as it is saved. |
| `t_validate_s` | seconds | 600 | OTA probation window. |
| `coredump_report` | bool | `true` | Publish one `sys`/`coredump` event on the first broker session after a panic or watchdog boot: the task, `pc`, `ra`, the cause and the crashed image's ELF hash. With it `false` nothing is published and the dump is still at `GET /api/v1/coredump`. |
| `timezone` | string | `UTC` | Display only; wire timestamps are UTC. |

## Validation

A document is rejected as a whole (HTTP 400) when: more than 8 probes
or a bad ROM id, `vin_min_mv` not below `vin_max_mv` (when both are
set), duplicate rule ids or id 0, static mode without an address, MQTT
enabled without a host, Modbus enabled without an allow-list, a
`schema_version` newer than 1, or a block switch section that is wrong:
enabled without a `host`, an `uplink_port` that is not a port, a bad
desired port or VLAN list, or - with both `switch` and `switch2` enabled - the two at
the same host or MAC, or one node cabled to both. A value that does
not parse (an unknown `escalation`, say) is a 400 with the parser's
message. Some things are fixed silently rather than rejected: node
entries outside 1..64 are dropped, rules beyond the first 16 are
dropped (check the count after an import), `t_soft_off_s`,
`vin_max_mv`, `host_detect_w` and `host_running_w` are clamped, and a
QoS above 2 becomes 1. IP and CIDR syntax is not validated by the core; a typo there
is what the commit-confirm step is for.

## Example export

```json
{
  "schema_version": 1,
  "net": {"ip_mode": "dhcp", "address": "", "gateway": "", "dns": [], "hostname": "",
          "mdns": true, "vlan": null, "sntp": "", "t_confirm_s": 300, "t_deadman_s": 3600},
  "mqtt": {"enabled": true, "host": "broker.site.example", "port": 8883, "tls": true,
           "ca_pem": "-----BEGIN CERTIFICATE-----\n...", "username": "granite-37adc7",
           "client_id": "", "site": "pod1", "topic_root": "granite", "qos": 1,
           "keepalive_s": 30, "t_state_s": 60, "auto_confirm_on_connect": false},
  "nodes": {"nodes": [{"node": 9, "name": "web-1", "boot_policy": "on", "led_sense": true,
                       "front_panel": true, "t_soft_off_s": 300, "escalation": "hold"},
                      {"node": 12, "boot_policy": "leave", "led_sense": false,
                       "front_panel": false, "t_soft_off_s": 120,
                       "escalation": "hold_then_cut"}],
            "plane_update": "manual",
            "probes": [{"rom": "28ff000000000001", "name": "inlet"}],
            "t_probe_s": 10, "vin_trim": 1.0, "vin_min_mv": 10000, "vin_max_mv": 14000,
            "host_detect_w": 3.0, "host_running_w": 15.0},
  "rules": {"rules": ["..."]},
  "sec": {"admin_password_set": true, "session_hours": 12, "max_login_fails": 5,
          "lockout_s": 60,
          "modbus": {"enabled": false, "port": 502, "unit_id": 1, "max_conn": 4, "allow": []},
          "id_on_plain_http": true, "fleet_recovery_pubkey_pem": "", "device_cert_pem": ""},
  "sys": {"device_id": "", "log_level": "warn", "t_validate_s": 600,
          "coredump_report": true, "timezone": "UTC"}
}
```
