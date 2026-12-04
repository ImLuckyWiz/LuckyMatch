#!/usr/bin/env bash
set -euo pipefail

PREFIX="${PREFIX:-$HOME/.local}"

rm -f "$PREFIX/bin/luckymatch-desktop"
rm -f "$PREFIX/bin/luckymatch-cli"
rm -f "$PREFIX/share/applications/luckymatch.desktop"
rm -f "$PREFIX/share/icons/hicolor/512x512/apps/luckymatch.png"
rm -f "$PREFIX/share/icons/hicolor/scalable/apps/luckymatch.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$PREFIX/share/applications" >/dev/null 2>&1 || true
fi

echo "LuckyMatch uninstalled from $PREFIX"
