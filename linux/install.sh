#!/bin/sh
# Installs HexaPhoto for the current user. Remove it with: ./install.sh --uninstall
set -e
cd "$(dirname "$0")"
bin="$HOME/.local/bin"; data="${XDG_DATA_HOME:-$HOME/.local/share}"
if [ "$1" = --uninstall ]; then
    rm -f "$bin/hexaphoto" "$data/applications/hexaphoto.desktop" "$data/icons/hicolor/256x256/apps/hexaphoto.png"
    echo "Removed HexaPhoto. Preferences stay in $data/hexaphoto."; exit
fi
mkdir -p "$bin" "$data/applications" "$data/icons/hicolor/256x256/apps"
install -m755 hexaphoto "$bin/hexaphoto"
install -m644 hexaphoto.png "$data/icons/hicolor/256x256/apps/hexaphoto.png"
sed "s|^Exec=hexaphoto|Exec=\"$bin/hexaphoto\"|" hexaphoto.desktop > "$data/applications/hexaphoto.desktop"
echo "Installed. Find HexaPhoto in your app menu, or run $bin/hexaphoto"
