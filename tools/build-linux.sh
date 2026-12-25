#!/usr/bin/env bash
# Builds dist/HexaPhoto-v<version>-linux-<cpu>.tar.gz and .deb. Run it on Linux with Rust installed.
# Usage: tools/build-linux.sh [x64|x86|arm32]
# x86 (32-bit Intel and AMD) and arm32 (32-bit ARM, such as Raspberry Pi) also need cargo-zigbuild and zig.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1 | tr -d '\r')
cpu=${1:-x64}
case $cpu in
  x64) arch=amd64 target= ;;
  x86) arch=i386 target=i686-unknown-linux-gnu ;;
  arm32) arch=armhf target=armv7-unknown-linux-gnueabihf ;;
  *) echo "Unknown processor type: $cpu" >&2; exit 1 ;;
esac
name=HexaPhoto-v$version-linux-$cpu
work=target/linux-$cpu; rm -rf "$work"; mkdir -p "$work/$name" dist
if [ -n "$target" ]; then
  # glibc 2.31 keeps the program compatible with Debian 11 and Raspberry Pi OS 11.
  cargo zigbuild --release --locked --bin hexaphoto --target "$target.2.31"
  bin=target/$target/release/hexaphoto
else
  cargo build --release --locked
  bin=target/release/hexaphoto
fi
if [ -n "${ICON:-}" ]; then cp "$ICON" "$work/hexaphoto.png"; else cargo run --release --locked --example icon -- 256 "$work/hexaphoto.png"; fi
licenses() { for f in assets/fonts/*-OFL.txt; do echo "==== $(basename "$f" -OFL.txt) ===="; cat "$f"; echo; done; }

install -m755 "$bin" linux/install.sh "$work/$name"
cp linux/hexaphoto.desktop "$work/hexaphoto.png" "$work/$name"
licenses > "$work/$name/Font-licenses.txt"
tar -C "$work" --owner=0 --group=0 -czf "dist/$name.tar.gz" "$name"

deb=$work/deb
install -Dm755 "$bin" "$deb/usr/bin/hexaphoto"
install -Dm644 linux/hexaphoto.desktop "$deb/usr/share/applications/hexaphoto.desktop"
install -Dm644 "vendor/hexa-ui/mime/hexaphoto.xml" "$deb/usr/share/mime/packages/hexaphoto.xml"
install -Dm644 "$work/hexaphoto.png" "$deb/usr/share/icons/hicolor/256x256/apps/hexaphoto.png"
install -Dm644 "$work/$name/Font-licenses.txt" "$deb/usr/share/doc/hexaphoto/Font-licenses.txt"
glibc=$(readelf -V "$bin" | grep -o 'GLIBC_[0-9.]*' | sort -V | tail -1 | cut -d_ -f2)
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<C
Package: hexaphoto
Version: $version
Architecture: $arch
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
