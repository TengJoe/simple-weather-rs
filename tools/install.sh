#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
UUID="simple-weather-rs@TengJoe.github.io"
REPO="TengJoe/simple-weather-rs"
BIN_DIR="$HOME/.local/libexec/simple-weather-rs"
USER_BIN="$HOME/.local/bin"
EXT_DIR="${XDG_DATA_HOME:-$HOME/.local/share}/gnome-shell/extensions/$UUID"
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"

# Default: build from source when a checkout and cargo are both available,
# otherwise download the verified static binary from GitHub Releases.
MODE="auto"
RELEASE_VERSION=""

usage() {
    cat <<EOF
Usage: tools/install.sh [--from-source | --from-release [VERSION]]

  --from-source          Build weatherctl with cargo from this checkout
  --from-release [VER]   Download the static binary from GitHub Releases
                         (default: latest). Verifies SHA256SUMS.txt.
  (no flag)              Auto: build from source if cargo + Cargo.toml are
                         present, else fall back to --from-release latest
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --from-source)
            MODE="source"; shift ;;
        --from-release)
            MODE="release"
            if [[ $# -ge 2 && "$2" != --* ]]; then
                RELEASE_VERSION="$2"; shift 2
            else
                shift
            fi ;;
        -h|--help)
            usage; exit 0 ;;
        *)
            echo "Unknown argument: $1" >&2
            usage >&2
            exit 1 ;;
    esac
done

need() {
    command -v "$1" >/dev/null 2>&1 || {
        echo "Missing required command: $1" >&2
        case "$1" in
            glib-compile-schemas)
                echo "  Debian/Ubuntu: sudo apt install libglib2.0-dev-bin" >&2
                echo "  Fedora:        sudo dnf install glib2" >&2
                echo "  Arch:          sudo pacman -S glib2" >&2
                echo "  openSUSE:      sudo zypper install glib2-tools" >&2 ;;
        esac
        exit 1
    }
}

need glib-compile-schemas

if [[ "$MODE" == "auto" ]]; then
    if command -v cargo >/dev/null 2>&1 && [[ -f "$ROOT/Cargo.toml" ]]; then
        MODE="source"
    else
        MODE="release"
    fi
fi

# ---------------------------------------------------------------------------
# [1/4] Obtain the weatherctl binary
# ---------------------------------------------------------------------------
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
BINARY=""

if [[ "$MODE" == "source" ]]; then
    need cargo
    echo "==> [1/4] Building release weatherctl binary from source"
    cd "$ROOT"
    cargo build --release --locked 2>/dev/null || cargo build --release
    BINARY="$ROOT/target/release/weatherctl"
else
    need curl
    need tar
    need sha256sum
    need install

    ARCH="$(uname -m)"
    case "$ARCH" in
        x86_64|aarch64) TARGET="${ARCH}-unknown-linux-musl" ;;
        *)
            echo "No prebuilt static binary for architecture '$ARCH'." >&2
            echo "Install Rust and re-run with --from-source." >&2
            exit 1 ;;
    esac

    if [[ -n "$RELEASE_VERSION" ]]; then
        TAG="$RELEASE_VERSION"
        [[ "$TAG" == v* ]] || TAG="v$TAG"
    else
        TAG="$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" \
               | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n1)"
        if [[ -z "$TAG" ]]; then
            echo "Could not resolve the latest release of $REPO." >&2
            exit 1
        fi
    fi
    VERSION="${TAG#v}"
    NAME="weatherctl-${VERSION}-${TARGET}"
    BASE="https://github.com/$REPO/releases/download/$TAG"

    echo "==> [1/4] Downloading weatherctl $VERSION ($TARGET)"
    curl -fSL --proto '=https' --tlsv1.2 -o "$STAGE/$NAME.tar.gz" "$BASE/$NAME.tar.gz"
    curl -fSL --proto '=https' --tlsv1.2 -o "$STAGE/SHA256SUMS.txt" "$BASE/SHA256SUMS.txt"

    echo "    Verifying SHA256"
    ( cd "$STAGE" && grep " $NAME.tar.gz\$" SHA256SUMS.txt | sha256sum -c - )
    tar -C "$STAGE" -xzf "$STAGE/$NAME.tar.gz"
    BINARY="$STAGE/$NAME/weatherctl"
fi

# ---------------------------------------------------------------------------
# [2/4] Install binary
# ---------------------------------------------------------------------------
echo "==> [2/4] Installing weatherctl to $BIN_DIR"
install -Dm755 "$BINARY" "$BIN_DIR/weatherctl"
mkdir -p "$USER_BIN"
ln -sf "$BIN_DIR/weatherctl" "$USER_BIN/weatherctl"

# ---------------------------------------------------------------------------
# [3/4] Install GNOME Shell extension
# ---------------------------------------------------------------------------
echo "==> [3/4] Installing GNOME Shell extension to $EXT_DIR"
mkdir -p "$EXT_DIR/lib" "$EXT_DIR/icons" "$EXT_DIR/schemas"
cp -f "$ROOT"/extension/extension.js "$ROOT"/extension/prefs.js "$ROOT"/extension/metadata.json \
      "$ROOT"/extension/stylesheet.css "$ROOT"/extension/stylesheet-dark.css \
      "$ROOT"/extension/stylesheet-light.css \
      "$EXT_DIR/"
cp -f "$ROOT"/extension/lib/weatherHelpers.js "$EXT_DIR/lib/"
cp -f "$ROOT"/extension/icons/*.svg "$EXT_DIR/icons/"
# Meteocons is MIT-licensed: ship its licence text alongside the icons.
cp -f "$ROOT"/extension/icons/LICENSE-METEOCONS.txt "$EXT_DIR/icons/"
cp -f "$ROOT"/extension/schemas/org.gnome.shell.extensions.simple-weather-rs.gschema.xml "$EXT_DIR/schemas/"
glib-compile-schemas --strict "$EXT_DIR/schemas"

# ---------------------------------------------------------------------------
# [4/4] systemd user timer (skipped cleanly on non-systemd systems)
# ---------------------------------------------------------------------------
echo "==> [4/4] Configuring systemd user timer (skipped cleanly on non-systemd systems)"
if command -v systemctl >/dev/null 2>&1 && systemctl --user status >/dev/null 2>&1; then
    mkdir -p "$UNIT_DIR"
    cat >"$UNIT_DIR/simple-weather-rs.service" <<EOF
[Unit]
Description=SimpleWeather RS oneshot weather fetcher
After=network-online.target

[Service]
Type=oneshot
ExecStart=$BIN_DIR/weatherctl fetch
EOF
    cat >"$UNIT_DIR/simple-weather-rs.timer" <<EOF
[Unit]
Description=Periodic weather refresh for SimpleWeather RS

[Timer]
OnBootSec=45s
OnUnitActiveSec=15min
Persistent=true

[Install]
WantedBy=timers.target
EOF
    systemctl --user daemon-reload
    systemctl --user enable --now simple-weather-rs.timer
else
    echo "    systemd --user not active; extension will still fetch asynchronously on demand."
fi

if command -v gnome-extensions >/dev/null 2>&1; then
    gnome-extensions enable "$UUID" 2>/dev/null || true
fi

# `gnome-extensions enable` fails silently for a UUID the running Shell has not
# scanned yet (first install on Wayland). Fall back to writing the setting
# directly so the extension comes up after the next log out / log in.
if command -v gsettings >/dev/null 2>&1; then
    ENABLED="$(gsettings get org.gnome.shell enabled-extensions)"
    if [[ "$ENABLED" != *"'$UUID'"* ]]; then
        if [[ "$ENABLED" == "@as []" || "$ENABLED" == "[]" ]]; then
            NEW_LIST="['$UUID']"
        else
            NEW_LIST="${ENABLED%]}, '$UUID']"
        fi
        gsettings set org.gnome.shell enabled-extensions "$NEW_LIST" \
            && echo "    Registered $UUID in org.gnome.shell enabled-extensions"
    fi
fi

echo "Installed SimpleWeather RS. On Wayland, log out and back in if this is a first install or JS upgrade."
