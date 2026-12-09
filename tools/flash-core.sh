#!/usr/bin/env bash
# Flash a plane core over SWD and record its identity.
#
#   tools/flash-core.sh --log ~/Granite/Infra/granite_cph01/flash/README.md
#
# One run, with the core powered and the probe on J5/J6:
#   1. builds plane-fd (release) from this checkout
#   2. reads the chip's 96-bit unique ID (UID, 0x1FFF7590) and device ID
#      over SWD: the core's serial, since cores carry no other one
#   3. flashes and reads the boot log over RTT for a few seconds
#   4. checks the log: `MCP2518FD up` is CAN ok, anything else a failure
#   5. with --log FILE, appends a row to the flash log table (UID as the
#      serial, plane address from SW1, CAN result)
#
# Exits non-zero when the CAN chip did not come up (the row is still
# written, so a failed core is on record too). Write the UID's first
# word on the core's tie-on tag (the other two are shared by a batch).
#
# Options:
#   --log FILE      flash log markdown file to append a row to
#   --note TEXT     extra text for the log row's note
#   --probe SEL     probe VID:PID:serial (see `probe-rs list`)
#   --secs N        seconds of boot log to read (default 6)
#   --no-build      flash the existing build
#   --no-flash      do not flash: reset, read the log and record
#   --under-reset   connect under reset (if a plain connect fails)

set -euo pipefail

REPO=$(cd "$(dirname "$0")/.." && pwd)
FW="$REPO/firmware/plane-fd"
CHIP=STM32G070CBTx
ELF="$FW/target/thumbv6m-none-eabi/release/plane-fd"
UID_BASE=0x1FFF7590     # RM0454 (STM32G0x0), 3 x 32-bit words
DBG_IDCODE=0x40015800   # DEV_ID in bits 11:0

LOG="" NOTE="" PROBE="" SECS=6 BUILD=1 FLASH=1 UNDER_RESET=0

die() { echo "error: $*" >&2; exit 1; }
say() { echo "== $*"; }

while [ $# -gt 0 ]; do
    case "$1" in
        --log) LOG=$2; shift 2 ;;
        --note) NOTE=$2; shift 2 ;;
        --probe) PROBE=$2; shift 2 ;;
        --secs) SECS=$2; shift 2 ;;
        --no-build) BUILD=0; shift ;;
        --no-flash) FLASH=0; BUILD=0; shift ;;
        --under-reset) UNDER_RESET=1; shift ;;
        -h|--help) sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) die "unknown option $1 (see --help)" ;;
    esac
done
[ -z "$LOG" ] || [ -f "$LOG" ] || die "no flash log at $LOG"
command -v probe-rs >/dev/null || die "probe-rs not found (see tools/check-flash-env.sh)"

PR=(--chip "$CHIP")
[ -n "$PROBE" ] && PR+=(--probe "$PROBE")
[ "$UNDER_RESET" = 1 ] && PR+=(--connect-under-reset)

# ---------------------------------------------------------------- 1. build
COMMIT=$(git -C "$REPO" rev-parse --short HEAD)
DIRTY=""
git -C "$REPO" diff --quiet HEAD -- firmware || DIRTY="+dirty"
if [ "$BUILD" = 1 ]; then
    git -C "$REPO" fetch -q 2>/dev/null || echo "   (fetch failed: offline? building $COMMIT as is)"
    behind=$(git -C "$REPO" rev-list --count HEAD..@{u} 2>/dev/null || echo 0)
    [ "$behind" = 0 ] || echo "   warning: this checkout is $behind commits behind upstream (git pull first?)"
    say "building plane-fd at $COMMIT$DIRTY"
    (cd "$FW" && cargo build --release)
fi
[ -f "$ELF" ] || die "no build at $ELF (run without --no-build)"

# ---------------------------------------------------------------- 2. identity
say "reading UID"
words=$(probe-rs read "${PR[@]}" b32 "$UID_BASE" 3 2>/dev/null) \
    || die "cannot read the core over SWD: supply on, probe seated? (or --under-reset)"
read -r w0 w1 w2 <<<"${words#*: }"   # "0x1fff7590: w0 w1 w2"
CORE_UID="$w0-$w1-$w2"
idcode=$(probe-rs read "${PR[@]}" b32 "$DBG_IDCODE" 1 2>/dev/null || echo "x: 0")
idcode=${idcode#*: }
DEV=$(printf '0x%03x' $((0x$idcode & 0xfff)))
echo "   uid       $CORE_UID"
echo "   device    $DEV"

# ---------------------------------------------------------------- 3. flash + log
out=$(mktemp)
trap 'rm -f "$out"' EXIT
if [ "$FLASH" = 1 ]; then
    say "flashing $COMMIT$DIRTY, then ${SECS} s of boot log"
    timeout -s INT "$SECS" probe-rs run "${PR[@]}" "$ELF" >"$out" 2>&1 || true
else
    say "reset, then ${SECS} s of boot log"
    probe-rs reset "${PR[@]}" >/dev/null 2>&1 || die "reset failed"
    timeout -s INT "$SECS" probe-rs attach "${PR[@]}" "$ELF" >"$out" 2>&1 || true
fi
grep -E '\[(INFO|WARN|ERROR) *\]' "$out" | head -12 || true

# ---------------------------------------------------------------- 4. check
ADDR=$(sed -n 's/.*plane-fd at \(0x[0-9a-fA-F]*\).*/\1/p' "$out" | head -1)
if grep -q 'MCP2518FD up' "$out"; then
    CAN="CAN ok"; rc=0
elif reason=$(sed -n 's/.*MCP2518FD not configured (\([^)]*\)).*/\1/p' "$out" | head -1) && [ -n "$reason" ]; then
    CAN="CAN FAIL ($reason)"; rc=1
elif [ "$FLASH" = 1 ] && ! grep -q 'plane-fd at' "$out"; then
    tail -20 "$out" >&2
    die "no boot log: flash failed? (output above; nothing logged)"
else
    CAN="CAN FAIL (no MCP2518FD line in ${SECS} s)"; rc=1
fi
say "$CAN"

# ---------------------------------------------------------------- 5. log
if [ -n "$LOG" ]; then
    if [ "$FLASH" = 1 ]; then what="flashed"; else what="checked"; fi
    printf '| %s | core | %s (%s) | %s%s | %s | %s, addr %s, %s%s |\n' \
        "$(date +%F)" "$CORE_UID" "$DEV" "$COMMIT" "$DIRTY" "$USER" "$what" \
        "${ADDR:-?}" "$CAN" "${NOTE:+, $NOTE}" >> "$LOG"
    say "appended a row to $LOG (commit it)"
fi
say "done: core $CORE_UID"
exit $rc
