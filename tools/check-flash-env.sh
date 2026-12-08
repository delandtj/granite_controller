#!/usr/bin/env bash
# Check that this machine can build and flash the controller (granite-fw,
# ESP32-C6 over USB) and a plane core (plane-fd, STM32G070 over SWD).
# Read-only unless --build is given.
#
#   tools/check-flash-env.sh           check tools, toolchains, udev, groups
#   tools/check-flash-env.sh --build   also run both release builds (the
#                                      first granite-fw build downloads
#                                      ESP-IDF v5.5.5: do it on a good link)
#
# The reference is firmware/README.md ("Toolchain install", "Flash and
# monitor") and firmware/plane-fd/README.md.
set -u

root=$(cd "$(dirname "$0")/.." && pwd)
fw="$root/firmware/granite-fw"
core="$root/firmware/plane-fd"
fail=0
warn=0

ok()   { printf '  ok    %s\n' "$*"; }
bad()  { printf '  FAIL  %s\n' "$*"; fail=$((fail + 1)); }
note() { printf '  warn  %s\n' "$*"; warn=$((warn + 1)); }
have() { command -v "$1" >/dev/null 2>&1; }

need_cmd() { # name hint
    if have "$1"; then
        v=$("$1" --version 2>/dev/null | head -1)
        ok "$1: ${v:-$(command -v "$1")}"
    else
        bad "$1 missing ($2)"
    fi
}

echo "== repo"
if git -C "$root" rev-parse --git-dir >/dev/null 2>&1; then
    git -C "$root" fetch -q 2>/dev/null || note "git fetch failed (offline?)"
    counts=$(git -C "$root" rev-list --left-right --count '@{u}...HEAD' 2>/dev/null || echo "? ?")
    set -- $counts
    if [ "$1" = 0 ]; then ok "up to date with upstream (ahead $2)"; else note "behind upstream by $1 commits: git pull"; fi
else
    bad "$root is not a git checkout"
fi

echo "== common build tools"
need_cmd git "pacman -S git"
need_cmd cmake "pacman -S cmake"
need_cmd ninja "pacman -S ninja"
need_cmd python3 "pacman -S python"
need_cmd gzip "for firmware/web/build.sh"
need_cmd rustup "https://rustup.rs"

echo "== controller (granite-fw, ESP32-C6)"
if have rustup; then
    tc=nightly-2026-10-08
    if rustup toolchain list | grep -q "^$tc"; then
        ok "$tc installed"
        if rustup component list --toolchain "$tc" --installed 2>/dev/null | grep -q '^rust-src'; then
            ok "$tc rust-src"
        else
            bad "$tc rust-src missing: rustup component add rust-src clippy --toolchain $tc"
        fi
    else
        bad "$tc missing: rustup toolchain install $tc -c rust-src -c clippy"
    fi
fi
need_cmd ldproxy "cargo install ldproxy (Arch: pacman -S ldproxy)"
need_cmd espflash "cargo install espflash (Arch: pacman -S espflash); 4.x expected"

# libclang 21 for bindgen; 23 breaks the esp-idf-sys bindings.
lc="${LIBCLANG_PATH:-}"
if [ -n "$lc" ]; then
    if ls "$lc"/libclang.so* >/dev/null 2>&1; then ok "LIBCLANG_PATH=$lc"; else bad "LIBCLANG_PATH=$lc has no libclang.so"; fi
    case "$lc" in *llvm21*) ;; *) note "LIBCLANG_PATH is not an llvm21 dir: check it is libclang 21" ;; esac
elif [ -e /usr/lib/llvm21/lib/libclang.so ]; then
    note "libclang 21 present but LIBCLANG_PATH unset: export LIBCLANG_PATH=/usr/lib/llvm21/lib"
else
    bad "libclang 21 not found (Arch: pacman -S clang21; then export LIBCLANG_PATH=/usr/lib/llvm21/lib)"
fi

if [ -n "${CARGO_TARGET_DIR:-}" ]; then
    bad "CARGO_TARGET_DIR is set ($CARGO_TARGET_DIR): unset it, esp-idf-sys then ignores sdkconfig.defaults"
fi

idf="$fw/.embuild/espressif/esp-idf/v5.5.5"
idf_global="$HOME/.espressif/esp-idf/v5.5.5"
if [ -d "$idf" ] || [ -d "$idf_global" ]; then
    ok "ESP-IDF v5.5.5 already downloaded"
else
    note "ESP-IDF v5.5.5 not downloaded yet: the first granite-fw build fetches it (run with --build on a good link)"
fi
if [ -f "$fw/target/riscv32imac-esp-espidf/release/build/bootloader.bin" ] \
   || ls "$fw"/target/riscv32imac-esp-espidf/release/build/esp-idf-sys-*/out/build/bootloader/bootloader.bin >/dev/null 2>&1; then
    ok "a release build exists (bootloader.bin found)"
else
    note "no granite-fw release build yet"
fi

echo "== plane core (plane-fd, STM32G070)"
if have rustup; then
    if rustup target list --toolchain stable --installed 2>/dev/null | grep -q thumbv6m-none-eabi; then
        ok "stable thumbv6m-none-eabi"
    else
        bad "thumbv6m-none-eabi missing: rustup target add thumbv6m-none-eabi --toolchain stable"
    fi
    if rustup component list --toolchain stable --installed 2>/dev/null | grep -q '^llvm-tools'; then
        ok "stable llvm-tools"
    else
        note "llvm-tools missing (image size only): rustup component add llvm-tools --toolchain stable"
    fi
fi
need_cmd probe-rs "cargo install probe-rs-tools --locked (Arch: pacman -S probe-rs)"

echo "== USB access"
if compgen -G '/etc/udev/rules.d/*probe-rs*.rules' >/dev/null || compgen -G '/usr/lib/udev/rules.d/*probe-rs*.rules' >/dev/null; then
    ok "probe-rs udev rules installed"
else
    note "no probe-rs udev rules: https://probe.rs/docs/getting-started/probe-setup/ (or run probe-rs as root)"
fi
grp=$(id -nG)
case " $grp " in
    *" uucp "*|*" dialout "*) ok "in uucp/dialout (for /dev/ttyACM*)" ;;
    *) note "not in uucp or dialout: sudo usermod -aG uucp $USER (Debian: dialout), then log in again" ;;
esac
acm=$(ls /dev/ttyACM* 2>/dev/null | tr '\n' ' ')
[ -n "$acm" ] && ok "serial ports now: $acm" || echo "  info  no /dev/ttyACM* (controller not plugged in)"
if have probe-rs; then
    probes=$(timeout 10 probe-rs list 2>/dev/null | grep -v -i 'no debug probes' | grep -c .)
    [ "$probes" -gt 0 ] && ok "probe-rs sees a probe" || echo "  info  probe-rs sees no probe (ST-LINK not plugged in)"
fi

echo "== not in git (copy by hand if this trip needs them)"
for f in "$root"/firmware/*recovery_token*; do
    [ -e "$f" ] && ok "$(basename "$f")" || echo "  info  no firmware/*recovery_token* files (only for board recovery)"
done
[ -f "$HOME/.local/share/granite-mqtt/ca.crt" ] && ok "bench MQTT CA" || echo "  info  no bench MQTT CA (only to talk to the bench broker)"

if [ "${1:-}" = "--build" ]; then
    echo "== build: plane-fd"
    (cd "$core" && cargo build --release) && ok "plane-fd release" || bad "plane-fd build"
    echo "== build: granite-fw (first run downloads and compiles ESP-IDF)"
    (cd "$fw" && cargo build --release) && ok "granite-fw release" || bad "granite-fw build"
fi

echo
echo "$fail failed, $warn warnings"
[ "$fail" = 0 ]
