#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
export B="${AYUZ_BUILD_DIR:-$PWD/target/vendor}"
mkdir -p "$B" dist
rev=32dea9ab01b43c1c050ccd3d2354e67696b8590c
if ! test -d "$B/asusctl/.git"; then
    git clone --no-checkout https://github.com/OpenGamingCollective/asusctl.git "$B/asusctl"
    git -C "$B/asusctl" checkout --detach "$rev"
fi
bash packaging/ubuntu/prepare.sh
for dir in packaging/gnome/*; do glib-compile-schemas --strict "$dir/schemas"; done
cargo test --locked
cargo build --release --locked
deb=dist/asus-core_1.1.1_amd64.deb
cargo deb --no-build --deb-version '1:1.1.1-1' -o "$deb"
dpkg-deb --info "$deb"
(cd dist && sha256sum "${deb##*/}") > "$deb.sha256"
