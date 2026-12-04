#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
APP_DIR="$PREFIX/share/applications"
ICON_PNG_DIR="$PREFIX/share/icons/hicolor/512x512/apps"
ICON_SVG_DIR="$PREFIX/share/icons/hicolor/scalable/apps"

install -d "$BIN_DIR" "$APP_DIR" "$ICON_PNG_DIR" "$ICON_SVG_DIR"

if [ -f "$SCRIPT_DIR/luckymatch-desktop" ]; then
    install -m 755 "$SCRIPT_DIR/luckymatch-desktop" "$BIN_DIR/luckymatch-desktop"
fi
if [ -f "$SCRIPT_DIR/luckymatch-cli" ]; then
    install -m 755 "$SCRIPT_DIR/luckymatch-cli" "$BIN_DIR/luckymatch-cli"
fi

if [ -f "$SCRIPT_DIR/luckymatch.desktop" ]; then
    install -m 644 "$SCRIPT_DIR/luckymatch.desktop" "$APP_DIR/luckymatch.desktop"
fi
if [ -f "$SCRIPT_DIR/luckymatch.png" ]; then
    install -m 644 "$SCRIPT_DIR/luckymatch.png" "$ICON_PNG_DIR/luckymatch.png"
fi
if [ -f "$SCRIPT_DIR/luckymatch.svg" ]; then
    install -m 644 "$SCRIPT_DIR/luckymatch.svg" "$ICON_SVG_DIR/luckymatch.svg"
fi

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$PREFIX/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "LuckyMatch installed to $PREFIX"
echo "Make sure $BIN_DIR is in your PATH."
