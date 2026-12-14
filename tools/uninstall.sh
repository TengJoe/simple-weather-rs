#!/usr/bin/env bash
set -euo pipefail

UUID="simple-weather-rs@TengJoe.github.io"
EXT_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/gnome-shell/extensions/$UUID"
BIN_DIR="$HOME/.local/libexec/simple-weather-rs"
USER_BIN="$HOME/.local/bin/weatherctl"
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"

if command -v gnome-extensions >/dev/null 2>&1; then
    gnome-extensions disable "$UUID" 2>/dev/null || true
fi

if command -v systemctl >/dev/null 2>&1 && systemctl --user status >/dev/null 2>&1; then
    systemctl --user disable --now simple-weather-rs.timer 2>/dev/null || true
    rm -rf "$UNIT_DIR/simple-weather-rs.timer" "$UNIT_DIR/simple-weather-rs.timer.d" "$UNIT_DIR/simple-weather-rs.service"
    systemctl --user daemon-reload 2>/dev/null || true
fi

rm -rf "$EXT_DIR" "$BIN_DIR"
if [[ -L "$USER_BIN" ]]; then
    rm -f "$USER_BIN"
fi

echo "Uninstalled SimpleWeather RS. User config (~/.config/simple-weather-rs) and cache (~/.cache/simple-weather-rs) were preserved."
