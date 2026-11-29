# The setup page

The controller serves its own web page. It needs no internet and loads
nothing from outside: the page is built into the firmware image.

## Where to find it

| Address | What answers |
|---|---|
| `https://granite-xxxxxx.local/` or `https://<ip>/` (port 443) | The setup page and the [HTTP API](../reference/http-api.md). |
| `http://granite-xxxxxx.local/id` (port 80) | The device id, MAC, firmware version and certificate fingerprint, without a login. |
| Anything else on port 80 | A redirect (301) to the same path on HTTPS. |

The certificate is self-signed and different on every board, so the
browser warns the first time. Compare its fingerprint with the one
`/id` shows before you accept it (see
[First setup over the network](../commissioning/first-setup.md)).

## Logging in

A board with no admin password opens on the **First setup** panel:
set a password of at least 8 characters, then write down the recovery
token it shows once. After that the page opens on **Log in**. A login
lasts 12 hours; **log out** is top right. Five wrong passwords lock the
login for 60 s. Both numbers are settings: **Login policy** on the
Security page.

The page itself uses only the HTTP API, with the session cookie. For
scripts, create an API token on the Security page instead.

## The pages

The tabs along the top are Status, Network, MQTT, Switch, Nodes, Rules,
Security, Firmware and Maintenance. The Status page refreshes every
3 s while the browser tab is visible.

### Status

- **Nodes**: one row per present node: number, name, rail state
  (`power`), what the host is doing (`host`), watts, slot temperature,
  faults, and the last plane job with its result. The buttons send the
  usual verbs: on, off, cycle and reset, with the rest (force_off,
  force_button_off, force_power_off, press, power_on, power_off,
  clear_latch) in a drop-down. A node configured without a front panel
  gets no reset, press or force_button_off. The buttons are greyed out
  while a job runs on the slot; the page then waits for the job's
  result and shows it in a bar at the top. What each verb does is in
  [Controlling nodes](nodes.md).
- **Power on all (staggered)** sends `on_all`.
- **Sensors**: probes, board temperature, input voltage, the dry
  contacts (open or closed) and uptime.
- **Network**, **MQTT** and **Firmware**: short summaries of what the
  other tabs configure, including whether the broker is connected and
  whether an image is on probation.
- **Planes**: every plane that answers: address, type, firmware, bus
  voltage, temperature, boot count, uptime, image state and its unit
  boards. **log** reads that plane's own log ring over the link and
  shows it below the table - the plane's view of itself, a few dozen
  lines, not the controller's log. It says `stale` when the plane did
  not answer and the lines are the ones the controller already had.
- **Block switch**: only there when a switch section is enabled and the
  controller has polled it. Per switch: reachable, firmware, MAC,
  uptime, whether it is managed, what has drifted from the desired
  state, which ports carry VLAN 1 that should not, and a row per port
  with admin state, link, speed, VLAN, the node cabled to it and the
  MACs seen there.

After an unplanned restart (a panic, a watchdog or a brown-out) a red
banner sits at the top of the Status page until someone acknowledges
it: the reason, the panic message or the task and address that
crashed, the firmware, when it happened and how long the controller
had been up, with a link to download the coredump and an
**Acknowledge** button. See
[Recovery](recovery.md#after-a-crash).

When a staged configuration change waits for confirmation, a bar at
the top says which sections and how many seconds are left, with a
**Confirm** button.

### Network

Address mode (DHCP or static), address, gateway, DNS, hostname, VLAN,
SNTP server, the confirm window and the static dead-man. **Stage and
apply** applies the change at once but keeps it only if you confirm it
within the window, from the new address if it changed; otherwise the
board goes back to the old settings. See
[Network configuration](../commissioning/network.md).

### MQTT

Broker host and port, username, client id, site, topic root, QoS,
keepalive, state republish period and the broker's CA. Staged and
confirmed like the network settings. The **Broker credentials** form
below it sets the password, or a client certificate and key, through a
separate call, so they never appear in an export. See
[MQTT](../commissioning/mqtt.md).

### Switch

The block switch of a block, and on a controller that serves two
blocks the second one as well. One form; the **Section** select at the
top says whether it is editing `switch` or `switch2`, and switching
reloads the form from the controller.

Whether the controller talks to the switch at all (`enabled`), whether
it may write (`manage`), whether it puts the desired state back when
the switch drifts (`enforce`), the management address, the MAC from
provisioning, the login user, the protected uplink port and the five
poll periods. Then the desired state: the VLAN table (a complete list,
so a VLAN not in it is deleted), the maximum frame size, loop
prevention, a row per port (mode, access or native VLAN, the tagged
VLANs of a trunk, admin state, speed, and which node is cabled there),
storm control and the switch's own management address. Anything left
empty or unticked is not managed: the switch keeps what it has.

**Stage and apply** writes the whole section, so the form is what the
section becomes. The change is staged like a network change and really
applied to the switch, but not saved into the switch's flash until you
confirm it; without a confirm both go back. The switch's login
password is a controller secret, not settable here or anywhere else in
the API. The one-off commands (`switch_port`, `switch_save`,
`switch_reconcile`, `switch_reboot`, `switch_factory_reset`) are MQTT
and API only. Every field and what it does:
[Configuration](../reference/configuration.md) and the operator guide
`firmware/docs/switch.md`.

### Nodes

- **Per-node settings**: one row per present node, plus rows for
  configured nodes that are not present (marked in the Present
  column). Name, boot policy, LED sense, front panel, soft-off time and
  escalation, as described in
  [Nodes and boot policy](../commissioning/nodes.md). **Add an entry for
  node** creates a row for a node that is not there yet; a row can be
  dropped. **Reload from the controller** discards unsaved edits.
- **Planes and sensors**: the plane firmware update policy (no effect
  yet), probe read period, input voltage trim and window, and the two
  power thresholds `host_detect_w` and `host_running_w`.
- **Probes**: the 1-wire probes by ROM id, with a name each and their
  current reading. **Scan the 1-wire bus** looks for new ones.

**Save** writes the whole nodes section at once.

### Rules

One row per rule: on/off, id, name, source (with its node, plane or
unit number and unit), comparison, threshold, hysteresis, hold time,
what to do when the source is missing, the action, its target and the
rearm condition. **Add rule** and **Save**. See
[Rules and standalone behaviour](../commissioning/rules.md).

### Security

- **Admin password**: change it (the current one is required).
- **Login policy**: how long a session cookie lives, how many wrong
  passwords lock the login and for how long, and whether `/id` is also
  served on plain HTTP. Part of the `sec` section, so it is staged like
  a network change.
- **API tokens**: create a named token, shown once; revoke old ones.
- **Device certificate**: the current fingerprint, and an upload for
  your own certificate and key. The new pair is only served after a
  reboot.
- **Fleet recovery key**: the public key for fleet recovery (see
  [Recovery](recovery.md)).
- **Modbus TCP allow-list**: port, unit id, connection limit and the
  allowed peers. Staged, so confirm it like a network change. See
  [Modbus TCP](../commissioning/modbus.md).

### Firmware

The two image slots with their state and version, the running one and,
for an image on probation, how long it has left to validate itself.
**Upload** takes a signed `.bin`; **Mark running image valid** and
**Roll back to the previous image** do what they say. See
[Firmware updates](firmware-updates.md).

**Unplanned restarts** shows the crash record: how many unplanned
restarts there have been, how many since the last acknowledgement, and
the last one in full. **Acknowledge** clears the Status banner; **Clear
the counter** also zeroes the count and forgets the last record. The
coredump download is here too.

### Maintenance

- **System**: the `sys` section - device id, log level, the OTA
  validation window, the time zone (display only) and whether a
  core-dump summary is published on the next boot. Saved straight
  through, no confirm. The log level applies at once; the device id and
  the validation window are read at boot, so reboot after changing
  them.
- **Configuration**: **Export JSON** downloads the whole configuration
  without secrets; **Import JSON** loads one back.
- **Log**: the last lines of the controller's log, with **Refresh**.
- **Reboot the controller**: node power is not touched by a controller
  restart.
- **Factory reset**: erases configuration, password and tokens. Type
  the device id to confirm.

## What the page does not cover

Everything on the page is also in the HTTP API, but not the other way
round. These are API, console or MQTT only for now: the one-off block
switch commands (enable or disable a port, save the switch's running
config, reconcile, reboot it, factory reset it), the raw command route
`POST /api/v1/cmd` behind them, and the per-port switch counters, which
are published to MQTT and not shown here.

The block switch's own login password is in neither: it is a
controller secret with no route of its own, so it stays the factory
`admin` until provisioning changes it (ADR 0006 component 19).
