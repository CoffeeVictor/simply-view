#!/bin/sh
set -eu
cd "$(dirname "$0")"

binary="$HOME/.local/bin/simply-view"
applications="${XDG_DATA_HOME:-$HOME/.local/share}/applications"

cargo build --locked --release
install -Dm755 "${CARGO_TARGET_DIR:-target}/release/simply-view" "$binary"
# xdg-mime treats quotes around a simple executable path as literal characters.
# Keep desktop-entry quoting for paths that need it, e.g. a home with spaces.
case "$binary" in
    *[!a-zA-Z0-9_./-]*) executable="\"$binary\"" ;;
    *) executable="$binary" ;;
esac
desktop-file-install --dir="$applications" --rebuild-mime-info-cache \
    --set-key=Exec --set-value="$executable %f" simply-view.desktop
printf 'Installed %s and registered Simply View in Open With.\n' "$binary"

if [ "${1:-}" = "--default" ]; then
    sed -n 's/^MimeType=//p' simply-view.desktop | tr ';' '\n' |
    while IFS= read -r mime; do
        if [ -n "$mime" ]; then
            gio mime "$mime" simply-view.desktop
        fi
    done
fi
