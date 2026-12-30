#!/usr/bin/env bash
# Both fab sets of core C13. Usage: tools/core_fab.sh <out dir>   -> <out dir>/g070, <out dir>/g0b1
set -euo pipefail
T=$(cd "$(dirname "$0")" && pwd); P=$T/../../pp-48-core-fd; N=pp-48-core-fd
mkdir -p "$1"; O=$(realpath "$1"); W=$(mktemp -d); trap 'rm -rf "$W"' EXIT
export PCBKIT_CONFIG=$P/pcbkit.toml
one() {
    mkdir -p "$W/$1" "$O/$1"
    cp "$P/$N.kicad_pro" "$W/$1/"
    if [ "$1" = g0b1 ]; then python3 "$T/core_g0b1.py" "$P/$N.kicad_pcb" "$W/$1/$N.kicad_pcb"; else cp "$P/$N.kicad_pcb" "$W/$1/"; fi
    kicad-cli pcb drc --severity-error --refill-zones --exit-code-violations -o "$O/$1.drc.rpt" "$W/$1/$N.kicad_pcb"
    ~/Electronics/pcbkit/bin/pcbkit jlcfab "$W/$1/$N.kicad_pcb" "$O/$1"
}
one g070 > "$O/g070.log" 2>&1 & a=$!
one g0b1 > "$O/g0b1.log" 2>&1 & b=$!
wait $a; wait $b
