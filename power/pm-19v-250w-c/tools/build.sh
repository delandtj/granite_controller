#!/usr/bin/env bash
# PM-19V-250W-C: schematic, then rev B's routed board with only the changed
# parts and nets replaced (tools/from_b.py), krt-reroute for the two
# supervisor nets, DRC. Run from anywhere: tools/build.sh [scratch dir]
# KRT is not guaranteed to repeat itself: check the DRC line at the end.
set -euo pipefail
cd "$(dirname "$0")/.."
S=${1:-${TMPDIR:-/tmp}/pm-19v-250w-c}
mkdir -p "$S/out"
N=pm-19v-250w-c
export PCBKIT_CONFIG=$PWD/pcbkit.toml KRT_EXTRA="--max-ripup 0"
python3 tools/gensch.py
kicad-cli sch erc --severity-all --exit-code-violations -o "$S/erc.rpt" $N.kicad_sch
kicad-cli sch export netlist --format kicadxml -o "$S/net.xml" $N.kicad_sch >/dev/null
python3 tools/from_b.py "$S/net.xml" ../pm-19v-250w-b/pm-19v-250w-b.kicad_pcb "$S/out/$N.kicad_pcb"
cp "$S/out/$N.kicad_pcb" $N.kicad_pcb
~/Electronics/pcbkit/bin/pcbkit krt-reroute --keep /OV_KILL /VAUX > "$S/rr.log" 2>&1 || true
kicad-cli pcb drc --schematic-parity --severity-all --refill-zones --exit-code-violations -o "$S/drc.rpt" $N.kicad_pcb
