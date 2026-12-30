#!/usr/bin/env bash
# Core C13 from the C12 board: schematic, ERC, new netlist on the board, core_c13.py, krt-reroute for the nets that ran
# under U3, belly pad vias, DRC, isolation check. Usage: tools/core_c13.sh <C12 .kicad_pcb> [scratch dir]
# C12's board: git show 4752353:power/pp-48-core-fd/pp-48-core-fd.kicad_pcb
# KRT is not guaranteed to repeat itself: read the DRC line at the end.
set -euo pipefail
SRC=$(realpath "$1"); T=$(cd "$(dirname "$0")" && pwd); S=${2:-${TMPDIR:-/tmp}/core-c13}
N=pp-48-core-fd
mkdir -p "$S/w"
python3 "$T/gensch.py" core
cd "$T/../../$N"
export PCBKIT_CONFIG=$PWD/pcbkit.toml KRT_EXTRA="${KRT_EXTRA:---max-ripup 0}"
kicad-cli sch erc --severity-all --exit-code-violations -o "$S/erc.rpt" $N.kicad_sch
kicad-cli sch export netlist --format kicadxml -o "$S/net.xml" $N.kicad_sch >/dev/null
python3 "$T/fdsync.py" "$SRC" "$S/net.xml" "$PWD" "$S/w/sync.kicad_pcb"
python3 "$T/core_c13.py" "$S/w/sync.kicad_pcb" "$S/w/$N.kicad_pcb"
cp "$S/w/$N.kicad_pcb" $N.kicad_pcb
~/Electronics/pcbkit/bin/pcbkit krt-reroute --keep /MCU/ADR1 /MCU/ADR2 /MCU/SWCLK /SCL2 /CAN_RX \
    /MCU/UART_TX /MCU/UART_RX > "$S/rr.log" 2>&1 || { tail -5 "$S/rr.log"; exit 1; }
python3 "$T/core_c13_vias.py" $N.kicad_pcb "$S/w/$N.kicad_pcb"
cp "$S/w/$N.kicad_pcb" $N.kicad_pcb
kicad-cli pcb drc --schematic-parity --severity-all --refill-zones -o "$S/drc.rpt" $N.kicad_pcb
python3 "$T/isocheck.py" $N.kicad_pcb
