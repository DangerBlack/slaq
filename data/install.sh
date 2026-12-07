#!/usr/bin/env sh
# Installs slaq for the current user, from the unzipped release folder:
#   ~/.local/bin/slaq                                         the program
#   ~/.local/share/applications/slaq.desktop                  the menu entry
#   ~/.local/share/icons/hicolor/scalable/apps/slaq.svg       the icon
# The menu entry gets absolute paths. No sudo. Run it again to update;
# `./install.sh --uninstall` removes the three.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
bin="$HOME/.local/bin/slaq"
desktop="$HOME/.local/share/applications/slaq.desktop"
icon="$HOME/.local/share/icons/hicolor/scalable/apps/slaq.svg"

refresh() {
    command -v update-desktop-database >/dev/null 2>&1 \
        && update-desktop-database -q "$HOME/.local/share/applications" 2>/dev/null || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 \
        && gtk-update-icon-cache -q -f -t "$HOME/.local/share/icons/hicolor" 2>/dev/null || true
}

if [ "${1:-}" = "--uninstall" ]; then
    rm -f "$bin" "$desktop" "$icon"
    refresh
    echo "slaq removed. Your login and settings stay in ~/.config/slaq and the keyring."
    exit 0
fi

for f in slaq slaq.desktop slaq.svg; do
    [ -f "$here/$f" ] || { echo "install.sh: $f is missing next to this script" >&2; exit 1; }
done

install -Dm755 "$here/slaq" "$bin"
install -Dm644 "$here/slaq.svg" "$icon"
# The menu entry names the program and the icon by absolute path, so it works
# before ~/.local/bin is on the session's PATH and without an icon-theme cache
# (Cinnamon's menu showed no icon for a bare `Icon=slaq`).
mkdir -p "$(dirname "$desktop")"
sed -e "s|^Exec=slaq |Exec=\"$bin\" |" -e "s|^Icon=slaq\$|Icon=$icon|" \
    "$here/slaq.desktop" > "$desktop.tmp"
chmod 644 "$desktop.tmp"
mv "$desktop.tmp" "$desktop"
refresh

echo "Installed $("$bin" --version) into $HOME/.local."

case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *)
        echo
        echo "~/.local/bin is not on your PATH yet, so the menu entry and the 'slaq'"
        echo "command will not find the program. On most distributions logging out and"
        echo "back in fixes it (~/.profile adds the folder once it exists)."
        ;;
esac

echo
echo "Next: log in once from a terminal, then start slaq from the menu."
echo "    slaq login"
