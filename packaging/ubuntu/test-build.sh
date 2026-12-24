#!/bin/bash
set -euo pipefail
out="/proc/$$/cwd/target/f10-test"
mkdir -p "$out"
src=packaging/f10-led
sed '/^#include/d' "$src/ayuz_f10.c" > "$out/driver.inc"
gcc -Wall -Werror -I"$out" "$src/test_mock.c" -o "$out/test_mock"
"$out/test_mock"
for root in /lib/modules/*/build; do
    test -f "$root/Makefile" || continue
    kernelver=$(basename "$(dirname "$root")")
    dkms_tree="$out/$kernelver"
    source "$src/dkms.conf"
    dir="$dkms_tree/$PACKAGE_NAME/$PACKAGE_VERSION/build"
    mkdir -p "$dir"
    cp "$src/ayuz_f10.c" "$src/Makefile" "$dir/"
    # Kbuild resolves spaces in absolute paths incorrectly. Keep the procfs alias for this build.
    make --no-print-directory -C "$dir" -f "/lib/modules/$kernelver/build/Makefile" M="$dir" CURDIR="$dir" srcroot="$dir" abs_output="$dir" W=1 modules
    test "$(modinfo -F vermagic "$dir/ayuz_f10.ko" | cut -d' ' -f1)" = "$kernelver"
    echo "F10 module built for $kernelver"
done
