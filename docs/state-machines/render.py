#!/usr/bin/env python3
"""Draw the firmware's state machines as SVG (needs graphviz `dot`).

    docs/state-machines/render.py

Each machine below is a list of (from, to, label) read from the source file
named beside it. When a step function changes, change its list and run this.
"*" is the entry point; "any" is every state of the machine.
"""
import pathlib
import subprocess
from concurrent.futures import ThreadPoolExecutor

HERE = pathlib.Path(__file__).parent
PLANE, CTRL = "#dbe9f6", "#dff0dc"
BAD, GOOD = "#f8d9d4", "#ffffff"
# States that read the host's power LED, and states that hold a button.
LED, BUTTON = "#fbeeb0", "#e6d9f2"

# name: (title, source, fill, direction, {state: extra}, transitions)
M = {
    "plane-unit-link": (
        "Unit board on one mux channel (UnitLink)",
        "plane-logic/src/unit_link.rs", PLANE, "TB",
        {"Lost": BAD, "Stuck": BAD},
        [
            ("*", "Absent", ""),
            ("Absent", "Configuring", "answers"),
            ("Absent", "Absent", "silent:\nscan again in 2 s"),
            ("Configuring", "Ready", "configured"),
            ("Configuring", "Relapsed", "at its defaults\nagain at once"),
            ("Relapsed", "Relapsed", "again: wait\n50 ms, doubling to 500 ms"),
            ("Relapsed", "Ready", "configured"),
            ("Configuring", "Absent", "2 NAKs,\nnever configured before"),
            ("Configuring", "Lost", "2 NAKs,\nknown unit"),
            ("Relapsed", "Lost", "2 NAKs"),
            ("Ready", "Ready", "configuration good\n(checked every 1 s)"),
            ("Ready", "Configuring", "configuration lost\n(= unit reset)"),
            ("Ready", "Suspect", "1 NAK"),
            ("Suspect", "Ready", "polled well"),
            ("Suspect", "Configuring", "configuration lost"),
            ("Suspect", "Lost", "2nd NAK"),
            ("Lost", "Configuring", "answers\n(scan every 2 s)"),
            ("any", "Stuck", "bus held low"),
            ("Stuck", "Configuring", "answers\n(scan every 2 s)"),
        ]),
    "plane-slot-sequence": (
        "One slot's running action (Phase)\nyellow reads the front panel's power LED, purple holds its button, blue needs no front panel",
        "plane-logic/src/sequencer.rs", PLANE, "TB",
        {"Done": GOOD, "Failed": BAD, "WaitLight": LED, "WaitDark": LED,
         "ConfirmDark": LED, "RawPress": BUTTON, "PressOn": BUTTON,
         "PressOff": BUTTON, "HoldOff": BUTTON},
        [
            ("*", "RawPress", "press, reset"),
            ("*", "ClearLatch", "clear_latch"),
            ("*", "WaitStagger", "on_all\n(slot is cut first)"),
            ("*", "CycleOff", "cycle\n(slot is cut first)"),
            ("*", "WaitLight", "on: rail up\n(LED lit already: done)"),
            ("*", "PressOff", "off\n(LED dark already: done)"),
            ("*", "HoldOff", "force_off, force_button_off:\nhold PWR"),
            ("*", "CutRail", "force_off with\nescalation cut"),
            ("RawPress", "Done", "time up"),
            ("ClearLatch", "Done", "time up"),
            ("WaitStagger", "Done", "its turn: rail on"),
            ("WaitStagger", "Failed", "ID fault, or no rail\nwithin 3 s"),
            ("CycleOff", "WaitLight", "off time over: rail on"),
            ("CycleOff", "Failed", "ID fault, or no rail\nwithin 3 s"),
            ("WaitLight", "Done", "LED lit"),
            ("WaitLight", "PressOn", "dark: press PWR once"),
            ("PressOn", "WaitLight", "300 ms over"),
            ("WaitLight", "Failed", "still dark:\nno_led_after_cycle"),
            ("PressOff", "WaitDark", "300 ms over"),
            ("WaitDark", "Done", "LED dark"),
            ("WaitDark", "HoldOff", "time up,\nescalate: hold PWR"),
            ("WaitDark", "CutRail", "time up,\nescalate: cut"),
            ("WaitDark", "Failed", "time up,\nno escalation"),
            ("HoldOff", "ConfirmDark", "5 s over"),
            ("ConfirmDark", "Done", "LED dark"),
            ("ConfirmDark", "CutRail", "still lit,\nmay cut"),
            ("ConfirmDark", "Failed", "still lit,\nmay not cut"),
            ("CutRail", "Done", "rail seen down\n(after 1 s)"),
            ("CutRail", "Failed", "not down\nafter 3 s"),
        ]),
    "plane-retry-window": (
        "Power-good drops of a slot (RetryWindow)",
        "plane-logic/src/model.rs", PLANE, "LR",
        {"Tripped": BAD},
        [
            ("*", "Clean", ""),
            ("Clean", "Counting", "power-good drop"),
            ("Counting", "Counting", "drop in the window: n + 1\ndrop after it: n = 1"),
            ("Counting", "Tripped", "n over the maximum:\nslot goes off"),
            ("Tripped", "Clean", "switched on by command"),
        ]),
    "plane-can-chip": (
        "The CAN chip MCP2518FD (ChipLink)",
        "plane-logic/src/can_link.rs", PLANE, "LR",
        {"Down": BAD},
        [
            ("*", "Down", ""),
            ("Down", "Down", "init failed:\nagain in 500 ms"),
            ("Down", "Up", "init ok"),
            ("Up", "Up", "check good\n(every 500 ms)"),
            ("Up", "Doubtful", "check bad"),
            ("Doubtful", "Up", "good after 50 ms"),
            ("Doubtful", "Down", "bad again:\ninit at once"),
        ]),
    "plane-update-transfer": (
        "Firmware coming in on the plane core (Transfer)",
        "plane-logic/src/update.rs", PLANE, "LR",
        {"Failed": BAD},
        [
            ("*", "Idle", ""),
            ("Idle", "Receiving", "begin"),
            ("Idle", "Failed", "begin refused,\nor commit"),
            ("Receiving", "Receiving", "data"),
            ("Receiving", "Ready", "commit:\nCRC good, swap marked"),
            ("Receiving", "Failed", "write or CRC error"),
            ("Receiving", "Idle", "abort"),
            ("Ready", "Idle", "abort:\nswap taken back"),
            ("Ready", "Receiving", "begin:\nswap taken back"),
            ("Failed", "Receiving", "begin"),
            ("Failed", "Idle", "abort"),
        ]),
    "plane-update-running": (
        "The image the plane core runs (Running)",
        "plane-logic/src/update.rs", PLANE, "LR",
        {"RolledBack": BAD, "Reset": BAD},
        [
            ("*", "Confirmed", "boot"),
            ("*", "Probation", "boot,\nnew image"),
            ("*", "RolledBack", "boot after\na swap back"),
            ("Probation", "Confirmed", "confirm"),
            ("RolledBack", "Confirmed", "confirm"),
            ("Probation", "Reset", "120 s without\na confirm"),
        ]),
    "ctrl-plane-link": (
        "Does a plane answer at this address (Link)",
        "granite-core/src/plane/client.rs", CTRL, "LR",
        {"Lost": BAD},
        [
            ("*", "NeverSeen", ""),
            ("NeverSeen", "Present", "answers a scan"),
            ("Present", "Lost", "too many\nfailed transactions"),
            ("Lost", "Present", "answers a scan"),
            ("Lost", "Forgotten", "operator:\nforget plane"),
            ("Forgotten", "Present", "answers a scan"),
        ]),
    "ctrl-slot-reading": (
        "What is known of a slot (SlotReading)",
        "granite-core/src/plane/model.rs", CTRL, "LR", {},
        [
            ("*", "Unread", ""),
            ("Unread", "Read", "SUMMARY or SLOT\narrives"),
            ("Read", "Read", "newer reading"),
            ("Read", "Unread", "plane lost"),
        ]),
    "ctrl-job": (
        "One job on a plane (JobState)",
        "granite-core/src/plane/job.rs", CTRL, "TB",
        {"Done": GOOD},
        [
            ("*", "Sending", "accepted"),
            ("*", "Done", "plane absent, already off,\nor conflict"),
            ("Sending", "Holding", "next stage has a delay\n(cycle, no front panel)"),
            ("Holding", "Sending", "delay over"),
            ("Sending", "Watching", "next stage only if needed\n(off, force_off)"),
            ("Watching", "Sending", "rail still up / host still drawing:\ncut the rail"),
            ("Watching", "Done", "not needed"),
            ("Sending", "CheckingLatch", "last result of on, power_on,\ncycle, clear_latch"),
            ("CheckingLatch", "Done", "slot read, or 3 s over"),
            ("Sending", "Done", "last result\nof any other verb"),
            ("any", "Done", "deadline, plane lost,\nwrite lost"),
        ]),
    "ctrl-front-panel": (
        "What a verb becomes, with and without a front panel (stages)",
        "granite-core/src/plane/command.rs", CTRL, "TB",
        {"front_panel\nset for the node?": 'shape=diamond, style=filled, fillcolor="#ffffff"',
         "Refused": BAD, "Done": GOOD, "Failed": BAD,
         "Plane runs the slot action\n(buttons and LED)": PLANE,
         "Still drawing over\nhost_running_w for 2 s?": 'shape=diamond, style=filled, fillcolor="#ffffff"',
         "Rail still up?": 'shape=diamond, style=filled, fillcolor="#ffffff"'},
        [
            ("*", "front_panel\nset for the node?", "verb on a node"),
            ("front_panel\nset for the node?", "Rail switched,\nnothing else",
             "no: on, off, force_off;\ncycle = off, 5 s, on"),
            ("front_panel\nset for the node?", "Refused", "no: reset, press,\nforce_button_off"),
            ("Rail switched,\nnothing else", "Done", "plane took the write;\nafter a rail-on: not tripped"),
            ("front_panel\nset for the node?", "Plane runs the slot action\n(buttons and LED)", "yes"),
            ("Plane runs the slot action\n(buttons and LED)", "Done", "on, cycle:\nLED lit"),
            ("Plane runs the slot action\n(buttons and LED)", "Failed",
             "on, cycle: LED stays dark\n(no_host_light), as with\na cable that is not plugged in"),
            ("Plane runs the slot action\n(buttons and LED)", "Still drawing over\nhost_running_w for 2 s?",
             "off ended well: LED dark,\nor no cable"),
            ("Plane runs the slot action\n(buttons and LED)", "Rail still up?", "force_off ended,\nhowever it went"),
            ("Still drawing over\nhost_running_w for 2 s?", "Done", "no, or not readable:\nrail stays up"),
            ("Still drawing over\nhost_running_w for 2 s?", "Rail cut", "yes"),
            ("Rail still up?", "Done", "no"),
            ("Rail still up?", "Rail cut", "yes,\nor not readable"),
            ("Rail cut", "Done", "plane took the write"),
        ]),
    "ctrl-command": (
        "One command, of one or more jobs (CommandState)",
        "granite-core/src/jobs.rs", CTRL, "LR", {"Done": GOOD},
        [
            ("*", "Pending", "accepted"),
            ("Pending", "Done", "its last job reported"),
        ]),
    "ctrl-rule": (
        "One rule (RuleStage)",
        "granite-core/src/rule_stage.rs", CTRL, "LR", {},
        [
            ("*", "Armed", ""),
            ("Armed", "Holding", "condition true"),
            ("Holding", "Armed", "condition gone"),
            ("Holding", "Fired", "true for hold_s (may be 0):\nrun the verb"),
            ("Fired", "Retry", "a verb that takes power\naway was refused"),
            ("Retry", "Retry", "every 5 s while true:\nask again"),
            ("Retry", "Fired", "accepted"),
            ("Fired", "Armed", "cleared, or ack"),
            ("Retry", "Armed", "cleared, or ack"),
        ]),
    "ctrl-config-push": (
        "Configuration sent to a plane (Push)",
        "granite-core/src/plane/config.rs", CTRL, "LR",
        {"Refused": BAD},
        [
            ("*", "Unknown", "no stored hash"),
            ("*", "Stored", "hash known"),
            ("Unknown", "Sent", "push"),
            ("Sent", "Stored", "stored event,\nor the hash moved"),
            ("Sent", "Unknown", "3 s without an answer,\nor plane lost"),
            ("Sent", "Refused", "3rd push\nwithout an answer"),
            ("Stored", "Sent", "plane has\nanother hash"),
        ]),
    "ctrl-commit-confirm": (
        "One staged section of the configuration (Stage)",
        "granite-core/src/confirm.rs", CTRL, "LR", {},
        [
            ("*", "Stored", ""),
            ("Stored", "Staged", "change staged:\ndeadline starts"),
            ("Staged", "Staged", "staged again:\nnew deadline"),
            ("Staged", "Promoting", "confirm"),
            ("Promoting", "Stored", "flash written"),
            ("Promoting", "Staged", "write failed,\nor staged again"),
            ("Staged", "Restoring", "deadline, or revert"),
            ("Restoring", "Staged", "staged again"),
            ("Restoring", "Stored", "old value back\n(net: restart)"),
        ]),
    "ctrl-switch-window": (
        "Block switch: change, confirm, save (Window)",
        "granite-core/src/switch/window.rs", CTRL, "TB", {},
        [
            ("*", "Clean", ""),
            ("Clean", "Unconfirmed", "staged: apply"),
            ("Unconfirmed", "Unconfirmed", "staged again,\nor written"),
            ("Unconfirmed", "SaveOwed", "confirmed: save"),
            ("Unconfirmed", "Clean", "confirm or revert,\nnothing written yet"),
            ("Unconfirmed", "Reverting", "revert"),
            ("Clean", "SaveOwed", "drift corrected: save"),
            ("SaveOwed", "Clean", "saved,\nor switch rebooted"),
            ("SaveOwed", "SaveOwed", "save failed:\nagain in 60 s"),
            ("SaveOwed", "Waiting", "new change staged:\nsave the old one first"),
            ("Waiting", "Unconfirmed", "saved: apply"),
            ("Waiting", "Waiting", "save failed:\nagain in 60 s"),
            ("Waiting", "SaveOwed", "new change confirmed\nor reverted"),
            ("Reverting", "Clean", "undone, switch rebooted,\nor another unit"),
            ("Reverting", "Reverting", "undo failed:\nagain in 10 s"),
            ("Reverting", "Unconfirmed", "staged again"),
        ]),
    "ctrl-switch-reach": (
        "Block switch: does it answer (Link)",
        "granite-core/src/switch/reach.rs", CTRL, "LR",
        {"Lost": BAD},
        [
            ("*", "Off", ""),
            ("Off", "Probing", "enabled"),
            ("any", "Probing", "new address"),
            ("Probing", "Up", "page read"),
            ("Probing", "Lost", "3 failures:\nunreachable"),
            ("Up", "Lost", "3 failures in a row:\nunreachable"),
            ("Lost", "Up", "page read"),
            ("any", "Off", "disabled"),
        ]),
    "ctrl-mqtt-ack": (
        "One answer owed over MQTT (AckStage)",
        "granite-core/src/acks.rs", CTRL, "LR", {"Answered": GOOD},
        [
            ("*", "AwaitReply", "command in"),
            ("AwaitReply", "AwaitReply", "job ended first:\nkeep that"),
            ("AwaitReply", "AwaitCompletion", "accepted"),
            ("AwaitReply", "Answered", "refused, final at once, time up,\nor the end was already kept"),
            ("AwaitCompletion", "Answered", "job ended,\nor time up"),
        ]),
    "ctrl-mqtt-session": (
        "Session with the broker (Stage)",
        "granite-core/src/session.rs", CTRL, "LR", {},
        [
            ("*", "Connecting", ""),
            ("Connecting", "Up", "connected"),
            ("Connecting", "Waiting", "failed"),
            ("Up", "Waiting", "lost"),
            ("Waiting", "Waiting", "reconnect after\n1 s, doubling to 60 s"),
            ("Waiting", "Up", "connected"),
        ]),
    "ctrl-deadman": (
        "Static address that nobody can reach (DeadMan)",
        "granite-core/src/deadman.rs", CTRL, "LR", {"Fired": BAD},
        [
            ("*", "Disarmed", ""),
            ("Disarmed", "Armed", "static address, gateway\nand link present"),
            ("Armed", "Armed", "ping gateway every 60 s;\nanswer or client: alive"),
            ("Armed", "Disarmed", "link or address lost,\nnew configuration"),
            ("Armed", "Fired", "t_deadman_s silent and\n2 pings missed: use DHCP"),
            ("Fired", "Disarmed", "new configuration"),
        ]),
    "ctrl-ota-probation": (
        "The image the controller runs (Image)",
        "granite-core/src/probation.rs", CTRL, "LR", {"Failed": BAD},
        [
            ("*", "Settled", "boot"),
            ("*", "Probation", "boot,\nnew image"),
            ("Probation", "Settled", "link up, plus broker or\nan authenticated request:\nmarked valid"),
            ("Probation", "Failed", "deadline:\nroll back"),
        ]),
    "ctrl-web-servers": (
        "The two web servers (Servers)",
        "granite-core/src/servers.rs", CTRL, "LR", {"Failed": BAD},
        [
            ("*", "Off", ""),
            ("Off", "Starting", "start"),
            ("Starting", "Running", "started"),
            ("Starting", "Failed", "did not start"),
            ("Failed", "Starting", "after 10 s,\nor start"),
            ("any", "Paused", "firmware pull:\nstop"),
            ("Paused", "Starting", "pull over"),
        ]),
}


def q(text):
    return '"' + text.replace('"', "'").replace("\n", "\\n") + '"'


def dot(title, source, fill, rank, extra, edges):
    out = [
        "digraph G {",
        f'rankdir={rank}; bgcolor="white"; pad=0.25; nodesep=0.45; ranksep=0.6;',
        f'label={q(title + chr(10) + "firmware/" + source)}; labelloc=t; fontsize=15;',
        'fontname="Helvetica"; node [fontname="Helvetica", fontsize=13];',
        'edge [fontname="Helvetica", fontsize=11, color="#555555"];',
        f'node [shape=box, style="rounded,filled", fillcolor="{fill}", color="#444444"];',
    ]
    starts = 0
    for a, b, _ in edges:
        for s in (a, b):
            if s in extra:
                look = extra[s] if "=" in extra[s] else f'fillcolor="{extra[s]}"'
                out.append(f"{q(s)} [{look}];")
    out.append('any [label="any state", style="rounded,dashed"];' if any(a == "any" for a, _, _ in edges) else "")
    for a, b, label in edges:
        style = ", style=dashed" if a == "any" else ""
        if a == "*":
            a = f"start{starts}"
            starts += 1
            out.append(f'{a} [shape=circle, label="", width=0.14, style=filled, fillcolor="#222222"];')
        out.append(f"{q(a)} -> {q(b)} [label={q(' ' + label.replace(chr(10), chr(10) + ' '))}{style}];")
    return "\n".join(out + ["}"])


def draw(item):
    name, spec = item
    svg = subprocess.run(["dot", "-Tsvg"], input=dot(*spec), text=True, capture_output=True, check=True)
    (HERE / f"{name}.svg").write_text(svg.stdout)
    return name, svg.stderr.strip()


if __name__ == "__main__":
    with ThreadPoolExecutor() as pool:
        for name, err in pool.map(draw, M.items()):
            print(name, err)
