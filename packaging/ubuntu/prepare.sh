#!/bin/bash
# Called from the Ayuz checkout with the project's build environment.
set -euo pipefail
source_dir="$B/asusctl"
out="$PWD/target/ayuz-bundle"
mkdir -p "$out"
test "$(git -C "$source_dir" rev-parse HEAD)" = 32dea9ab01b43c1c050ccd3d2354e67696b8590c
test -z "$(git -C "$source_dir" status --porcelain --untracked-files=no)"
(
 # Only change the bundled daemon's defaults, preserving existing asusd.ron.
 work="$B/asusctl-balanced"
 mkdir -p "$work"
 if ! test -f "$work/.balanced-v1"; then
   git -C "$source_dir" archive HEAD | tar -x -C "$work"
   sed -i -E 's/(platform_profile_on_(battery|ac): PlatformProfile::)(Quiet|Performance),/\1Balanced,/' "$work/asusd/src/config.rs"
   touch "$work/.balanced-v1"
 fi
 cd "$work"
 test "$(grep -Ec 'platform_profile_on_(battery|ac): PlatformProfile::Balanced,' asusd/src/config.rs)" = 4
 export CARGO_TARGET_DIR="$source_dir/target"
 export CARGO_HOME="$B/cargo-asus19" CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_OPT_LEVEL=2
 cargo build --locked --release -p asusd -p asusctl -j 6
)
for tool in asusd asusctl; do
    install -m755 "$source_dir/target/release/$tool" "$out/$tool"
    readelf -d "$out/$tool" | grep 'NEEDED'
done
cp "$B/asusctl-balanced/asusd/src/config.rs" "$out/asusd-config.rs"
cp "$source_dir/LICENSE" "$out/MPL-2.0"
cp "$source_dir/rog-aura/data/aura_support.ron" "$out/"
echo 'efa12e292c85be5051ef35ab74c39c489f17540b18de3d321b79a371e51c8d41  packaging/ubuntu/Ayuz-F10.der' | sha256sum --check
cp packaging/ubuntu/Ayuz-F10.der "$out/"
for hook in packaging/debian/* packaging/ubuntu/ayuz-hardware-generator; do sh -n "$hook"; done
udevadm verify packaging/udev/*.rules
/usr/bin/python3 -B packaging/ubuntu/test_hardware.py
