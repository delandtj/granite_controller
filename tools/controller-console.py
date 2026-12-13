#!/usr/bin/env python3
"""Run console commands on a Granite controller over its USB serial port.

Waits for the `granite> ` prompt (the controller may still be booting, or
may reset when the port opens), runs each command, and prints what the
commands answered as key=value lines:

    device=granite-b52b8f
    mac=d4:05:92:b5:2b:8c
    fw=...
    image=<commit>[+dirty]   (images from 2026-12-13 on)
    built=<ISO 8601 UTC>
    cert=<sha256>
    recovery=XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX-XXXX

Only the keys found are printed. Log lines the firmware prints in between
are ignored. Exit status 2 if no prompt appeared within --wait seconds.

Used by tools/flash-controller.sh; usable alone:

    tools/controller-console.py --port /dev/ttyACM0 id recovery-token
"""

import argparse
import re
import sys
import time

try:
    import serial
except ImportError:
    sys.exit("pyserial missing: pacman -S python-pyserial")

PROMPT = b"granite> "
ANSI = re.compile(rb"\x1b\[[0-9;]*[A-Za-z]")

FIELDS = {
    "device": re.compile(r"^device\s+(\S+)", re.M),
    "mac": re.compile(r"^mac\s+([0-9a-fA-F:]{17})", re.M),
    "fw": re.compile(r"^fw\s+(\S+)", re.M),
    "image": re.compile(r"^image\s+(\S+)", re.M),
    "built": re.compile(r"^built\s+(\S+)", re.M),
    "cert": re.compile(r"^cert\s+sha256\s+(\S+)", re.M),
    "recovery": re.compile(r"^recovery\s+([A-Z2-7]{4}(?:-[A-Z2-7]{4}){7})\s*$", re.M),
}


def open_port(path):
    s = serial.Serial()
    s.port = path
    s.baudrate = 115200
    s.timeout = 0.1
    # Keep DTR/RTS low so opening the port does not reset the C6 through
    # the USB Serial/JTAG's auto-reset logic (it may still reset; the
    # prompt wait below covers that).
    s.dtr = False
    s.rts = False
    s.open()
    return s


def wait_prompt(s, deadline):
    buf = b""
    last_cr = 0.0
    while time.monotonic() < deadline:
        now = time.monotonic()
        if now - last_cr > 1.5:
            s.write(b"\r")
            last_cr = now
        buf += s.read(4096)
        if PROMPT in buf:
            return True
    return False


def run(s, cmd, timeout=5.0):
    s.reset_input_buffer()
    s.write(cmd.encode() + b"\r")
    buf = b""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        buf += s.read(4096)
        # The reply ends at the next prompt after the echoed command.
        if buf.count(PROMPT) >= 1 and buf.rstrip().endswith(PROMPT.rstrip()):
            break
    return ANSI.sub(b"", buf).replace(b"\r", b"").decode("ascii", "replace")


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--port", default="/dev/ttyACM0")
    ap.add_argument("--wait", type=float, default=30.0,
                    help="seconds to wait for the console prompt")
    ap.add_argument("commands", nargs="+")
    a = ap.parse_args()

    deadline = time.monotonic() + a.wait
    s = None
    while s is None:
        try:
            s = open_port(a.port)
        except (serial.SerialException, OSError):
            if time.monotonic() > deadline:
                print(f"no port {a.port}", file=sys.stderr)
                return 2
            time.sleep(0.2)

    if not wait_prompt(s, deadline):
        print(f"no console prompt on {a.port} within {a.wait:.0f} s", file=sys.stderr)
        return 2

    text = "".join(run(s, c) for c in a.commands)
    s.close()

    found = {}
    for key, rx in FIELDS.items():
        m = rx.search(text)
        if m:
            found[key] = m.group(1)
    for key, val in found.items():
        print(f"{key}={val}")
    return 0 if found else 3


if __name__ == "__main__":
    sys.exit(main())
