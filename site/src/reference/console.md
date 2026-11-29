# Console commands

The USB-C port is an interactive console (USB Serial/JTAG, shows up as
`/dev/ttyACM0`). It asks for no password: physical access is full
access. It is not reachable over the network. Use `espflash monitor`
interactively, `picocom`, `screen` or any serial terminal; the baud
rate is irrelevant on USB.

```
granite> help
commands:
  id                    device id, mac, firmware, cert fingerprint
  status                net, ota slot and state, uptime, free heap
  net                   network detail
  set-password <pw>     set the admin password (first setup or reset)
  recovery-token        print the per-device recovery token again
  fleet-key             fleet recovery key fingerprint
  factory-reset CONFIRM erase config and secrets, keep factory, reboot
  ota-mark-valid        confirm the running image
  reboot                restart through the planned-reboot path
  crash                 the crash record: why the last unplanned restart
  crash ack             mark it seen (clears the page banner, fault 10)
  crash clear           zero the counter and drop the record
  log [n]               last n lines of the log ring (default 40)
  stacks                per-task stack headroom, worst first
  link                  plane link: kind, frames, errors, bus state
  i2c scan              addresses answering on the external bus (J8/J9)
  i2c read <a> <n>      read n bytes from address a
  i2c rreg <a> <r> <n>  write register r, read n bytes back
  i2c write <a> <b>...  write bytes (a register write is <r> <value>...)
                        numbers are hex with 0x or decimal
  help                  this list
```

| Command | Output |
|---|---|
| `id` | `device`, `mac`, `fw`, `built`, `cert sha256` |
| `status` | `net link up/down <mode> <ip> gw <gw>`, `ota running X (state), next Y`, `signing ...`, `plane <kind> (marker ok) link`, `uptime`, `heap free / low water`, `boot` reason, `time` source |
| `net` | link, mode, ip, netmask, gateway, IPv6 link-local, hostname, mDNS, time (`sntp` or `build stamp`); plus `deadman fired: dhcp was started as a fallback` and `confirm pending, N s left before a revert reboot` when applicable |
| `set-password <pw>` | `ok: admin password set`, or an error below 8 characters |
| `recovery-token` | `recovery <token>` and a reminder to keep it with the MAC |
| `fleet-key` | `fleet-key sha256 <fingerprint>` or `fleet-key none configured` |
| `factory-reset CONFIRM` | Erases config and secrets, keeps the `factory` namespace (recovery token, fleet key, device key and certificate), reboots. Without the literal `CONFIRM` it refuses. |
| `ota-mark-valid` | Ends probation of the running image |
| `reboot` | Planned reboot of the controller; the planes keep their nodes as they are, and no boot policy runs - those belong to a plane boot (see [Nodes and boot policy](../commissioning/nodes.md)) |
| `crash` | The crash record (see [After a crash](../operation/recovery.md)): `count`, `unacked`, this boot's counter, then the last record - reason, the panic message, the one-line summary, when it came back, and whether a coredump is in flash. `last none` on a controller that has never crashed |
| `crash ack` / `crash clear` | `ack` zeroes `unacked`, which drops the setup page's red banner and Modbus fault bit 10 and keeps the history; `clear` zeroes the counter and drops the record. Both print the record as it now stands, and both are in the security log |
| `log [n]` | Last `n` lines of the 16 KB log ring, then `-- N lines kept` |
| `stacks` | Per-task stack headroom, the task closest to its limit first |
| `link` | The image's plane link kind (`canfd` on controller-fd) and whether its marker is sound; on a CAN FD image the transport's counters: frames in and out, blocked sends, timeouts (planes that are there and did not answer: should stay 0), the discovery scan's probes and unanswered probes (one per empty address every 10 s: normal), EVENTs, reassembly drops by reason, TEC / REC error counters and the bus-off count |
| `i2c scan` / `read` / `rreg` / `write` | A bench tool for add-on boards on the external I2C bus (J8/J9): `scan` lists the addresses that answer; `read <a> <n>` reads `n` bytes, `rreg <a> <r> <n>` writes register `r` and reads `n` bytes back, `write <a> <b>...` writes bytes. Addresses 0x08..0x77, `n` 1..32, numbers hex with `0x` or decimal. Answers `ok: ...` or `err: ...` |

`?` is an alias for `help`. Lines are limited to 512 characters;
backspace and Ctrl-C work.

A bench image built with the `crash-test` feature
(`cargo build --release --features crash-test` in
`firmware/granite-fw`) has two more: `crash test-panic` panics on
purpose and `crash test-wdt` spins a task until the task watchdog
resets the board, which is how the crash record is checked end to end.
No shipped image has either command compiled in.

The log ring is also what the Maintenance page and
`GET /api/v1/log/tail` show, and it captures the first boot lines
before the network is up, which is where a plane link, sensor or W5500
problem shows.

The console belongs to the controller only. A plane core has no
console: in service everything about it comes through the controller
(plane state, plane events, the plane verbs), and on the bench its
diagnostics come over SWD.
