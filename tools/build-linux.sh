#!/usr/bin/env bash
# Builds dist/HexaPhoto-v<version>-linux-x64.tar.gz and .deb. Run it on Linux with Rust installed.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
name=HexaPhoto-v$version-linux-x64
work=target/linux; rm -rf "$work"; mkdir -p "$work/$name" dist
cargo build --release --locked
cargo run --release --locked --example icon -- 256 "$work/hexaphoto.png"
licenses() { for f in assets/fonts/*-OFL.txt; do echo "==== $(basename "$f" -OFL.txt) ===="; cat "$f"; echo; done; }

install -m755 target/release/hexaphoto linux/install.sh "$work/$name"
cp linux/hexaphoto.desktop "$work/hexaphoto.png" "$work/$name"
licenses > "$work/$name/Font-licenses.txt"
tar -C "$work" --owner=0 --group=0 -czf "dist/$name.tar.gz" "$name"

deb=$work/deb
install -Dm755 target/release/hexaphoto "$deb/usr/bin/hexaphoto"
install -Dm644 linux/hexaphoto.desktop "$deb/usr/share/applications/hexaphoto.desktop"
install -Dm644 "$work/hexaphoto.png" "$deb/usr/share/icons/hicolor/256x256/apps/hexaphoto.png"
install -Dm644 "$work/$name/Font-licenses.txt" "$deb/usr/share/doc/hexaphoto/Font-licenses.txt"
glibc=$(objdump -T target/release/hexaphoto | grep -o 'GLIBC_[0-9.]*' | sort -V | tail -1 | cut -d_ -f2)
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<C
Package: hexaphoto
Version: $version
Architecture: amd64
Section: graphics
Priority: optional
Maintainer: HexaPro521 <224296389+HexaPro521@users.noreply.github.com>
Depends: libc6 (>= $glibc), libgcc-s1, libxkbcommon0, libxkbcommon-x11-0, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, libwayland-client0, libegl1
Recommends: mesa-vulkan-drivers, xdg-desktop-portal
Description: Layered image editor
 HexaPhoto edits images with layers, masks, effects and filters,
 and reads and writes layered PSD files.
C
dpkg-deb --build --root-owner-group "$deb" "dist/$name.deb"
echo "Built $name (needs glibc $glibc or newer)"
