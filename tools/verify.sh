#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MODE="quick"
if [[ "${1:-}" == "--live" ]]; then
    MODE="live"
elif [[ "${1:-}" != "" && "${1:-}" != "--quick" ]]; then
    echo "Usage: $0 [--quick | --live]" >&2
    exit 2
fi

PASS=0
TMP_PATHS=()
cleanup_tmps() {
    if ((${#TMP_PATHS[@]} > 0)); then
        rm -rf "${TMP_PATHS[@]}"
    fi
}
trap cleanup_tmps EXIT

step() {
    local name="$1"
    shift
    echo "==> [$((PASS + 1))] $name"
    "$@"
    PASS=$((PASS + 1))
}

cd "$ROOT"

# 1. Rust unit + CLI functional tests
step "Rust unit & CLI functional tests (cargo test)" cargo test --quiet

# 2. JS unit, Bento symmetry, GSettings schema & icon asset contract tests
step "JS unit & schema/icon contract tests" node tests/test_extension.mjs

# 2b. Industry standards compliance (EGO, WMO-4677, WCAG 2.1 AA, NIST, EPA/WHO, BLNS/OWASP)
step "Industry standards & fuzz compliance tests" node tests/test_standards.mjs

# 3. Strict GSettings schema compilation (to temp dir so repo stays clean)
check_schema_compile() {
    local tmpd
    tmpd="$(mktemp -d)"
    TMP_PATHS+=("$tmpd")
    glib-compile-schemas --strict --targetdir="$tmpd" extension/schemas
}
step "Compile GSettings schema (--strict)" check_schema_compile

# 4. ESM syntax validation for all JS files
check_esm() {
    local tmp
    for f in extension/extension.js extension/prefs.js extension/lib/weatherHelpers.js; do
        tmp="$(mktemp --suffix=.mjs)"
        TMP_PATHS+=("$tmp")
        cp "$f" "$tmp"
        node --check "$tmp"
    done
}
step "Validate ESM syntax (extension.js, prefs.js, weatherHelpers.js)" check_esm

# 5. Extension pack validation
check_pack() {
    local tmpd zip_path listing
    tmpd="$(mktemp -d)"
    TMP_PATHS+=("$tmpd")
    gnome-extensions pack extension -o "$tmpd" \
        --extra-source=lib \
        --extra-source=icons \
        --extra-source=stylesheet-dark.css \
        --extra-source=stylesheet-light.css \
        --schema=schemas/org.gnome.shell.extensions.simple-weather-rs.gschema.xml \
        --force
    zip_path="$tmpd/simple-weather-rs@TengJoe.github.io.shell-extension.zip"
    listing="$(unzip -Z1 "$zip_path")"
    for req in extension.js prefs.js stylesheet.css stylesheet-dark.css stylesheet-light.css metadata.json lib/weatherHelpers.js schemas/org.gnome.shell.extensions.simple-weather-rs.gschema.xml; do
        if ! grep -qx "$req" <<<"$listing"; then
            echo "Missing '$req' in packed extension zip" >&2
            return 1
        fi
    done
    if grep -qE '\.(bak|crashed)' <<<"$listing"; then
        echo "Unexpected backup/crash files inside packed extension zip:" >&2
        grep -E '\.(bak|crashed)' <<<"$listing" >&2
        return 1
    fi
}
step "Validate gnome-extensions pack bundle contents" check_pack

# 6. Deployed parity & systemd unit verification
check_deployed() {
    local inst="$HOME/.local/share/gnome-shell/extensions/simple-weather-rs@TengJoe.github.io"
    for f in extension.js prefs.js stylesheet.css stylesheet-dark.css stylesheet-light.css metadata.json lib/weatherHelpers.js schemas/org.gnome.shell.extensions.simple-weather-rs.gschema.xml; do
        diff -u "extension/$f" "$inst/$f"
    done
    diff -ru "extension/icons" "$inst/icons"
    test -f "$inst/schemas/gschemas.compiled"
    test -x "$HOME/.local/libexec/simple-weather-rs/weatherctl"
    if [[ -x "target/release/weatherctl" ]]; then
        cmp -s "target/release/weatherctl" "$HOME/.local/libexec/simple-weather-rs/weatherctl" || {
            echo "Deployed weatherctl differs from target/release/weatherctl" >&2
            return 1
        }
    fi
    systemd-analyze --user verify "$HOME/.config/systemd/user/simple-weather-rs.service" "$HOME/.config/systemd/user/simple-weather-rs.timer"
}
step "Verify deployed files & systemd user units" check_deployed

# 7. Deployed schema must not be stale
check_schema_freshness() {
    local inst="$HOME/.local/share/gnome-shell/extensions/simple-weather-rs@TengJoe.github.io"
    local xml="$inst/schemas/org.gnome.shell.extensions.simple-weather-rs.gschema.xml"
    local compiled="$inst/schemas/gschemas.compiled"
    if [[ ! -f "$xml" ]]; then
        echo "Deployed .gschema.xml is missing" >&2
        return 1
    fi
    if [[ ! -f "$compiled" ]]; then
        echo "Deployed gschemas.compiled is missing" >&2
        return 1
    fi
    if [[ "$xml" -nt "$compiled" ]]; then
        echo "Deployed gschemas.compiled is OLDER than its .gschema.xml" >&2
        echo "Run: glib-compile-schemas --strict $inst/schemas" >&2
        return 1
    fi
    # The compiled schema must actually expose every key the JS reads/writes/binds.
    local tmpd missing
    tmpd="$(mktemp -d)"
    TMP_PATHS+=("$tmpd")
    missing="$(
        GSETTINGS_SCHEMA_DIR="$inst/schemas" \
            gsettings list-keys org.gnome.shell.extensions.simple-weather-rs 2>/dev/null | sort > "$tmpd/schema_keys"
        grep -rhoE "settings\.(get_[a-z_]+|set_[a-z_]+|bind)\(['\"][a-z0-9-]+['\"]" "$inst" \
            | sed -E "s/.*\(['\"]([a-z0-9-]+)['\"]/\1/" | sort -u > "$tmpd/js_keys"
        comm -13 "$tmpd/schema_keys" "$tmpd/js_keys"
    )"
    if [[ -n "$missing" ]]; then
        echo "Deployed JS accesses GSettings keys absent from the compiled schema:" >&2
        echo "$missing" >&2
        return 1
    fi
}
step "Verify deployed GSettings schema is compiled & complete" check_schema_freshness

if [[ "$MODE" == "live" ]]; then
    check_live_geo() {
        local out
        out="$("$HOME/.local/libexec/simple-weather-rs/weatherctl" search-city 北京 --json)"
        node -e "const arr=JSON.parse(process.argv[1]); if (!arr.length || !arr[0].name.includes('北京')) process.exit(1);" "$out"
    }
    step "Live Open-Meteo geocoding check (北京)" check_live_geo

    check_live_locate() {
        local out
        out="$("$HOME/.local/libexec/simple-weather-rs/weatherctl" auto-locate --json)"
        node -e "const r=JSON.parse(process.argv[1]); if (!r.city || typeof r.latitude!=='number' || typeof r.longitude!=='number') process.exit(1);" "$out"
    }
    step "Live on-demand auto-locate check" check_live_locate

    check_live_fetch() {
        local out
        out="$("$HOME/.local/libexec/simple-weather-rs/weatherctl" fetch --force --json)"
        node -e "const s=JSON.parse(process.argv[1]); if (!s.current || !s.hourly?.length || !s.daily?.length || !s.current.sunrise) process.exit(1);" "$out"
    }
    step "Live Open-Meteo weather fetch check" check_live_fetch

    check_live_shell() {
        gnome-extensions info simple-weather-rs@TengJoe.github.io | grep -qE "(State|状态):[[:space:]]*(ACTIVE|ENABLED)"
        systemctl --user is-active --quiet simple-weather-rs.timer
    }
    step "Live GNOME extension & systemd timer active check" check_live_shell
fi

echo "ALL CHECKS PASSED ($PASS/$PASS in $MODE mode)"
