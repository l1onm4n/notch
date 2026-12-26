#!/bin/sh
# Installs Notch for this user only, no root needed.
#   ./install.sh              install
#   ./install.sh --autostart  install and start at login
#   ./install.sh --uninstall  remove (settings in ~/.config/notch stay)
set -eu
here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin/notch"
data=${XDG_DATA_HOME:-$HOME/.local/share}
config=${XDG_CONFIG_HOME:-$HOME/.config}
entry="$data/applications/notch.desktop"
icon="$data/icons/hicolor/scalable/apps/notch.svg"
auto="$config/autostart/notch.desktop"

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$bin" "$entry" "$icon" "$auto"
    echo "Notch entfernt."
    exit 0
fi
case "${1:-}" in
    "" | --autostart) ;;
    *) echo "Unbekannte Option: $1" >&2; exit 2 ;;
esac

install -Dm755 "$here/notch" "$bin"
install -Dm644 "$here/notch.svg" "$icon"
mkdir -p "$(dirname "$entry")"
printf '[Desktop Entry]\nType=Application\nName=Notch\nComment=Notch wie am Mac\nExec="%s"\nIcon=notch\nCategories=Utility;\nTerminal=false\n' "$bin" > "$entry"
if [ "${1:-}" = "--autostart" ]; then
    install -Dm644 "$entry" "$auto"
fi

# Loaded while running, so a missing one only shows up at the start
for lib in libfontconfig.so.1 libX11.so.6 libXcursor.so.1 libXrandr.so.2 libXi.so.6 libxkbcommon-x11.so.0; do
    if command -v ldconfig >/dev/null || [ -x /sbin/ldconfig ]; then
        PATH="$PATH:/sbin" ldconfig -p | grep -q "$lib" || echo "Hinweis: $lib fehlt, bitte über die Paketverwaltung nachinstallieren."
    fi
done
echo "Notch installiert. Start: über das Anwendungsmenü oder $bin"
