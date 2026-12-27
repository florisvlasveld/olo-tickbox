#!/bin/sh
# Takes away what install.sh put in PREFIX (~/.local unless given), and
# the login item that starts the reminder service. Close Tickbox first.
#
#   ./uninstall.sh [PREFIX]
#
# Your tasks stay in Todoist. The copy on this computer stays too, in
# ~/.local/share/tickbox, because it may hold changes Todoist never got.
# Sign out in Tickbox before you uninstall it and the copy and the token
# go as well.
set -eu
PREFIX=${1:-$HOME/.local}
case $PREFIX in /*) ;; *) PREFIX=$(pwd)/$PREFIX ;; esac
ID=io.github.florisvlasveld.Tickbox
rm -f "$PREFIX/bin/tickbox" \
    "$PREFIX/share/applications/$ID.desktop" "$PREFIX/share/applications/$ID.QuickAdd.desktop" \
    "$PREFIX/share/icons/hicolor/scalable/apps/$ID.svg"
# (A Tickbox somewhere else keeps its login item.)
ITEM="${XDG_CONFIG_HOME:-$HOME/.config}/autostart/$ID.Service.desktop"
if grep -qF "\"$PREFIX/bin/tickbox\"" "$ITEM" 2> /dev/null; then rm -f "$ITEM"; fi
# (What it knew about newer versions.)
STATE="${XDG_STATE_HOME:-$HOME/.local/state}/tickbox"
rm -f "$STATE/updates.json" "$STATE/updates.lock" "$STATE/install.lock"
rmdir "$STATE" 2> /dev/null || true
echo "Tickbox is removed from $PREFIX."
if [ -d "${XDG_DATA_HOME:-$HOME/.local/share}/tickbox" ]; then
    echo "Its copy of your tasks is still in ${XDG_DATA_HOME:-$HOME/.local/share}/tickbox. Delete that folder if you no longer need it."
fi
echo "The reminder service ends by itself."
