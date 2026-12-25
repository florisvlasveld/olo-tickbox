#!/bin/sh
# Installs Tickbox for Olo for this account: its program in PREFIX/bin,
# its desktop entries and its icon under PREFIX/share. PREFIX is ~/.local
# unless given. Run it from the unpacked folder:
#
#   ./install.sh [PREFIX]
#
# The program goes in under a new name first and is then renamed over the
# old one. A reminder service that is running sees that and starts itself
# again as the new one. A window that is open stays the old one until it
# is closed.
set -eu
PREFIX=${1:-$HOME/.local}
case $PREFIX in /*) ;; *) PREFIX=$(pwd)/$PREFIX ;; esac
HERE=$(cd "$(dirname "$0")" && pwd)
ID=io.github.florisvlasveld.Tickbox
OLD=; [ -e "$PREFIX/bin/tickbox" ] && OLD=1
mkdir -p "$PREFIX/bin" "$PREFIX/share/applications" "$PREFIX/share/icons/hicolor/scalable/apps"
cp "$HERE/bin/tickbox" "$PREFIX/bin/.tickbox.new"
chmod 755 "$PREFIX/bin/.tickbox.new"
mv -f "$PREFIX/bin/.tickbox.new" "$PREFIX/bin/tickbox"
# (By its path: Olo's session has only Olo's own folder on PATH.)
for entry in "$ID" "$ID.QuickAdd"; do
    sed "s|^Exec=tickbox|Exec=$PREFIX/bin/tickbox|" "$HERE/share/applications/$entry.desktop" > "$PREFIX/share/applications/$entry.desktop"
done
cp "$HERE/share/icons/hicolor/scalable/apps/$ID.svg" "$PREFIX/share/icons/hicolor/scalable/apps/$ID.svg"
echo "Tickbox is installed in $PREFIX ($(cat "$HERE/BUILT-FOR" 2> /dev/null || echo 'Olo release unknown'))."
if [ -n "$OLD" ]; then
    echo "A Tickbox window that is open is still the old version. Quit Tickbox and start it again."
fi
echo "Start it from Deskbar's Olo menu, under Other Applications, or run tickbox in Terminal."
echo "Once you have signed in, a reminder service starts with it and at each login."
