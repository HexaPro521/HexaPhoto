#!/usr/bin/env bash
# Builds dist/HexaPhoto-v<version>-macos.dmg for Apple silicon and Intel. Run it on a Mac with Rust installed.
# Set SIGN_IDENTITY to a Developer ID to sign for distribution; the default signature only works locally.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
export MACOSX_DEPLOYMENT_TARGET=11.0
work=target/macos; app=$work/stage/HexaPhoto.app
rm -rf "$work"; mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$work/HexaPhoto.iconset" dist
for t in aarch64-apple-darwin x86_64-apple-darwin; do rustup target add $t; cargo build --release --locked --target $t; done
lipo -create -output "$app/Contents/MacOS/hexaphoto" target/{aarch64,x86_64}-apple-darwin/release/hexaphoto
for s in 16 32 128 256 512; do
    cargo run -q --release --locked --example icon -- $s "$work/HexaPhoto.iconset/icon_${s}x$s.png"
    cargo run -q --release --locked --example icon -- $((s * 2)) "$work/HexaPhoto.iconset/icon_${s}x$s@2x.png"
done
iconutil -c icns -o "$app/Contents/Resources/HexaPhoto.icns" "$work/HexaPhoto.iconset"
sed "s/@VERSION@/$version/" macos/Info.plist > "$app/Contents/Info.plist"
for f in assets/fonts/*-OFL.txt; do echo "==== $(basename "$f" -OFL.txt) ===="; cat "$f"; echo; done > "$app/Contents/Resources/Font-licenses.txt"
codesign --force --sign "${SIGN_IDENTITY:--}" ${SIGN_IDENTITY:+--options runtime --timestamp} "$app"
codesign --verify --strict "$app"
ln -s /Applications "$work/stage/Applications"
dmg=dist/HexaPhoto-v$version-macos.dmg
# hdiutil sometimes reports "Resource busy" right after the files are written.
for i in 1 2 3; do hdiutil create -ov -volname HexaPhoto -srcfolder "$work/stage" -format UDZO "$dmg" && break; [ $i = 3 ] && exit 1; sleep 5; done
echo "Built $dmg"
