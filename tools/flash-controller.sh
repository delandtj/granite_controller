#!/usr/bin/env bash
# Flash a Granite controller over USB and record its identity.
#
#   tools/flash-controller.sh --entry cph01/pod1-block3
#
# One run does the whole job, for a blank board or a reflash:
#   1. installs what is missing (Arch: pacman via sudo, rustup toolchains)
#   2. builds granite-fw (release) from this checkout
#   3. waits for the controller on USB and flashes bootloader, partition
#      table and app (NVS, so config and keys, survives a reflash)
#   4. reads device id, MACs, firmware and the recovery token from the
#      console after boot (no need to catch the first-boot print)
#   5. records it: into the KeePassXC database as entry --entry
#      (password = recovery token, username = device id, notes = the
#      rest), or without --entry into a 0600 file under
#      ~/.config/granite/controllers/
#   6. with --log FILE, appends a row to a flash log table (no secrets)
#
# The recovery token is never printed unless --show-token is given.
#
# Options:
#   --entry GROUP/NAME   KeePassXC entry, e.g. cph01/pod1-block3
#   --kdbx PATH          database (default: $GRANITE_KDBX or
#                        ~/Granite/Infra/granite_cph01/secrets/granite.enc.kdbx)
#   --keyfile PATH       key file (default: $GRANITE_KEYFILE or
#                        ~/.config/granite/granite.keyx)
#   --log FILE           flash log markdown file to append a row to, e.g.
#                        ~/Granite/Infra/granite_cph01/flash/README.md
#   --port DEV           serial port (default: the one Espressif device)
#   --no-build           flash the existing build
#   --no-flash           only read and record (controller already flashed)
#   --no-install         do not install anything, fail instead
#   --show-token         also print the recovery token
#
# The database password is read from the terminal (or stdin when piped).

set -euo pipefail

REPO=$(cd "$(dirname "$0")/.." && pwd)
FW="$REPO/firmware/granite-fw"
TOOLCHAIN=nightly-2026-10-08
ELF="$FW/target/riscv32imac-esp-espidf/release/granite-fw"
BOOTLOADER="$FW/target/riscv32imac-esp-espidf/release/build/bootloader.bin"

ENTRY="" LOG="" PORT="" BUILD=1 FLASH=1 INSTALL=1 SHOW=0
KDBX=${GRANITE_KDBX:-$HOME/Granite/Infra/granite_cph01/secrets/granite.enc.kdbx}
KEYFILE=${GRANITE_KEYFILE:-$HOME/.config/granite/granite.keyx}

die() { echo "error: $*" >&2; exit 1; }
say() { echo "== $*"; }

while [ $# -gt 0 ]; do
    case "$1" in
        --entry) ENTRY=$2; shift 2 ;;
        --kdbx) KDBX=$2; shift 2 ;;
        --keyfile) KEYFILE=$2; shift 2 ;;
        --log) LOG=$2; shift 2 ;;
        --port) PORT=$2; shift 2 ;;
        --no-build) BUILD=0; shift ;;
        --no-flash) FLASH=0; BUILD=0; shift ;;
        --no-install) INSTALL=0; shift ;;
        --show-token) SHOW=1; shift ;;
        -h|--help) sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) die "unknown option $1 (see --help)" ;;
    esac
done

if [ -n "$ENTRY" ]; then
    case "$ENTRY" in */*) ;; *) die "--entry needs GROUP/NAME, e.g. cph01/pod1-block3" ;; esac
    [ -f "$KDBX" ] || die "no database at $KDBX
create it once:  keepassxc-cli db-create -p --set-key-file $KEYFILE $KDBX
(or pass --kdbx / set GRANITE_KDBX)"
    [ -f "$KEYFILE" ] || die "no key file at $KEYFILE (pass --keyfile or set GRANITE_KEYFILE)"
fi

# ---------------------------------------------------------------- 1. tools
say "tools"
need_pkgs=()
need() { command -v "$1" >/dev/null 2>&1 || need_pkgs+=("$2"); }
need git git
need python3 python
need espflash espflash
need ldproxy ldproxy
need cmake cmake
need ninja ninja
need rustup rustup
python3 -c 'import serial' 2>/dev/null || need_pkgs+=(python-pyserial)
[ -n "$ENTRY" ] && need keepassxc-cli keepassxc
[ -d /usr/lib/llvm21/lib ] || need_pkgs+=(clang21)
if [ ${#need_pkgs[@]} -gt 0 ]; then
    [ "$INSTALL" = 1 ] || die "missing: ${need_pkgs[*]} (pacman -S ${need_pkgs[*]})"
    command -v pacman >/dev/null || die "missing: ${need_pkgs[*]}; install them (not Arch: see firmware/README.md)"
    say "installing ${need_pkgs[*]}"
    sudo pacman -S --needed --noconfirm "${need_pkgs[@]}"
fi
if [ "$BUILD" = 1 ]; then
    if ! rustup toolchain list | grep -q "^$TOOLCHAIN"; then
        [ "$INSTALL" = 1 ] || die "missing rust toolchain $TOOLCHAIN"
        say "installing $TOOLCHAIN"
        rustup toolchain install "$TOOLCHAIN" -c rust-src -c clippy
    fi
fi
export LIBCLANG_PATH=${LIBCLANG_PATH:-/usr/lib/llvm21/lib}
unset CARGO_TARGET_DIR

# ---------------------------------------------------------------- 2. build
COMMIT=$(git -C "$REPO" rev-parse --short HEAD)
DIRTY=""
git -C "$REPO" diff --quiet HEAD -- firmware || DIRTY="+dirty"
if [ "$BUILD" = 1 ]; then
    git -C "$REPO" fetch -q 2>/dev/null || echo "   (fetch failed: offline? building $COMMIT as is)"
    behind=$(git -C "$REPO" rev-list --count HEAD..@{u} 2>/dev/null || echo 0)
    [ "$behind" = 0 ] || echo "   warning: this checkout is $behind commits behind upstream (git pull first?)"
    say "building granite-fw at $COMMIT$DIRTY (first build downloads ESP-IDF, several hundred MB)"
    (cd "$FW" && cargo build --release)
fi
if [ "$FLASH" = 1 ]; then
    [ -f "$ELF" ] && [ -f "$BOOTLOADER" ] || die "no build at $ELF (run without --no-build)"
fi

# ---------------------------------------------------------------- 3. port
find_port() {
    local p found=()
    for p in /dev/ttyACM*; do
        [ -e "$p" ] || continue
        udevadm info -q property -n "$p" 2>/dev/null | grep -q '^ID_VENDOR_ID=303a$' && found+=("$p")
    done
    [ ${#found[@]} -eq 1 ] && { echo "${found[0]}"; return 0; }
    [ ${#found[@]} -gt 1 ] && { echo "more than one controller: ${found[*]}; pass --port" >&2; return 2; }
    return 1
}
if [ -z "$PORT" ]; then
    say "waiting for a controller on USB (plug it in)"
    for _ in $(seq 1 600); do
        rc=0; PORT=$(find_port) || rc=$?
        [ "$rc" = 2 ] && exit 1
        [ -n "$PORT" ] && break
        sleep 0.2
    done
    [ -n "$PORT" ] || die "no controller showed up on USB within 2 minutes"
fi
say "controller on $PORT"
groups | grep -qw -e uucp -e dialout || echo "   warning: you are not in uucp/dialout; the port may be refused"

# ---------------------------------------------------------------- 4. flash
BASE_MAC=""
if [ "$FLASH" = 1 ]; then
    say "flashing (bootloader, partition table, app to ota_0)"
    out=$(mktemp); trap 'rm -f "$out"' EXIT
    # A blank board reboots every ~2.5 s; espflash catches it between resets.
    (cd "$FW" && espflash flash --non-interactive --port "$PORT" \
        --bootloader "$BOOTLOADER" \
        --partition-table partitions.csv \
        --target-app-partition ota_0 \
        --erase-parts otadata \
        "$ELF") 2>&1 | tee "$out" | grep -E 'Chip type|Flash size|MAC address|App/part|completed|ERROR|Error' || true
    grep -q 'Flashing has completed' "$out" || die "flashing failed (output above)"
    BASE_MAC=$(sed -n 's/^MAC address: *//p' "$out" | head -1)
fi

# ---------------------------------------------------------------- 5. read
say "reading identity from the console"
declare -A ID=()
while IFS='=' read -r k v; do ID[$k]=$v; done < <(
    python3 "$REPO/tools/controller-console.py" --port "$PORT" --wait 45 id recovery-token)
for k in device mac recovery; do
    [ -n "${ID[$k]:-}" ] || die "the console did not give '$k' (is it running granite-fw?)"
done
DEVICE=${ID[device]}
# The commit the image itself states (`image` in `id`, firmware from
# 2026-12-13 on); older images do not say, then the checkout's is used.
if [ -n "${ID[image]:-}" ]; then
    IMAGE=${ID[image]}
    if [ "$FLASH" = 1 ] && [ "$IMAGE" != "$COMMIT$DIRTY" ]; then
        echo "   WARNING: the controller runs $IMAGE, the checkout is $COMMIT$DIRTY"
    fi
else
    IMAGE="$COMMIT$DIRTY (checkout; image does not say)"
fi
NOW=$(date -u +%Y-%m-%dT%H:%MZ)
echo "   device    $DEVICE"
echo "   eth mac   ${ID[mac]}"
[ -n "$BASE_MAC" ] && echo "   base mac  $BASE_MAC (USB, espflash)"
echo "   fw        ${ID[fw]:-?}, image $IMAGE, built ${ID[built]:-?}"
echo "   cert      sha256 ${ID[cert]:-?}"
if [ "$SHOW" = 1 ]; then echo "   recovery  ${ID[recovery]}"; else echo "   recovery  (read; --show-token to print)"; fi

NOTES="device $DEVICE
eth mac ${ID[mac]}
base mac ${BASE_MAC:-?}
fw ${ID[fw]:-?}, image granite_controller $IMAGE, built ${ID[built]:-?}
cert sha256 ${ID[cert]:-?}
recorded $NOW by $USER@$(hostname)
password field = recovery token (POST /recover resets the controller)"

# ---------------------------------------------------------------- 6. record
if [ -n "$ENTRY" ]; then
    say "recording into $KDBX as $ENTRY"
    if [ -t 0 ]; then read -rs -p "   database password: " DBPW; echo; else read -r DBPW; fi
    kp() { keepassxc-cli "$@"; }
    group=${ENTRY%/*}
    # Group may already exist: then mkdir fails, which is fine.
    printf '%s\n' "$DBPW" | kp mkdir -q -k "$KEYFILE" "$KDBX" "$group" >/dev/null 2>&1 || true
    if existing=$(printf '%s\n' "$DBPW" | kp show -q -s -a password -k "$KEYFILE" "$KDBX" "$ENTRY" 2>/dev/null); then
        if [ "$existing" = "${ID[recovery]}" ]; then
            echo "   $ENTRY already holds this controller's token: nothing to change"
        else
            die "$ENTRY already exists with a DIFFERENT token: another controller? Not overwritten.
Token is still on the controller: rerun with --no-flash --entry <other name>"
        fi
    else
        printf '%s\n%s\n' "$DBPW" "${ID[recovery]}" | kp add -q -k "$KEYFILE" \
            -u "$DEVICE" --notes "$NOTES" -p "$KDBX" "$ENTRY" >/dev/null \
            || die "could not add $ENTRY (wrong database password?)"
        got=$(printf '%s\n' "$DBPW" | kp show -q -s -a password -k "$KEYFILE" "$KDBX" "$ENTRY")
        [ "$got" = "${ID[recovery]}" ] || die "$ENTRY written but the token does not read back"
        echo "   added $ENTRY (read back ok). Commit and push the database."
    fi
    unset DBPW
else
    dir="$HOME/.config/granite/controllers"
    (umask 077; mkdir -p "$dir")
    f="$dir/$DEVICE.txt"
    (umask 077; { echo "$NOTES"; echo "recovery ${ID[recovery]}"; } > "$f")
    say "recorded to $f (mode 600): move it into KeePassXC, then delete it"
fi

# ---------------------------------------------------------------- 7. log
if [ -n "$LOG" ]; then
    [ -f "$LOG" ] || die "no flash log at $LOG"
    if [ "$FLASH" = 1 ]; then what="flashed"; else what="recorded"; fi
    printf '| %s | controller | %s (%s) | %s | %s | %s%s |\n' \
        "$(date +%F)" "$DEVICE" "${ID[mac]}" "${ID[image]:-$COMMIT$DIRTY}" "$USER" "$what" \
        "${ENTRY:+, $ENTRY}" >> "$LOG"
    say "appended a row to $LOG (commit it)"
fi
say "done: $DEVICE"
