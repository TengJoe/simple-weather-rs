# SimpleWeather RS (简约天气)

English | [简体中文](README.zh-CN.md)

[![CI](https://github.com/TengJoe/simple-weather-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/TengJoe/simple-weather-rs/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/TengJoe/simple-weather-rs?style=flat-square&color=0969DA)](https://github.com/TengJoe/simple-weather-rs/releases/latest)
[![GNOME Shell 46–51](https://img.shields.io/badge/GNOME_Shell-46--51-4A86CF?style=flat-square)](https://github.com/TengJoe/simple-weather-rs#install)
[![Rust](https://img.shields.io/badge/Rust-weatherctl-DEA584?style=flat-square)](#cli)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-6E7781?style=flat-square)](LICENSE)

Zero-resident Rust weather backend (`weatherctl`) + GNOME Shell **46–51** top-bar
popover extension, inspired by [SimpleWeather](https://github.com/romanlefler/SimpleWeather).

A systemd user `oneshot` timer fetches the weather into a cache file and exits —
**there is no resident process**. The extension reads that cache and only spawns
`weatherctl` asynchronously when the cache is stale or you ask for a refresh.

![SimpleWeather RS — Dark & Light Popover](docs/screenshots/promo-cover.png)

<details>
<summary>Full Dark &amp; Light desktop screenshots</summary>

| Dark (简体中文 · QWeather) | Light (English · Open-Meteo &amp; NOAA) |
|---|---|
| ![Dark Popover](docs/screenshots/popover-dark.png) | ![Light Popover](docs/screenshots/popover-light.png) |

</details>

## Features

- **Providers** — Open-Meteo (default, no API key), QWeather / 和风天气 (optional, bring
  your own key). In mainland China the current conditions are calibrated against the
  nearest **NMC / 中央气象台** surface station.
- **Quota circuit breaker** — a local monthly counter blocks QWeather requests at the
  limit (default 40,000) and falls back to the free Open-Meteo · NMC path, so an
  overage can never be billed.
- **Alerts** — official warning banner plus five automatic categories (severe weather
  code, rain probability, gusts, AQI, temperature drop). Clicking a notification opens
  the popover.
- **UI** — 2×2 cross-aligned grid, metric gauge bars, hourly temperature sparkline,
  7-day range bars, bilingual (`Auto` / `简体中文` / `English`), Meteocons SVG icons.
- **Motion** — bar transitions, staggered card entrance and icon cross-fade, all gated
  by the system "reduce motion" setting.

## Install

```bash
git clone https://github.com/TengJoe/simple-weather-rs
cd simple-weather-rs
bash tools/install.sh
```

`install.sh` builds from source when `cargo` is available, otherwise downloads the
verified static binary from GitHub Releases:

```bash
bash tools/install.sh --from-source          # force a cargo build
bash tools/install.sh --from-release 0.1.0   # download + verify SHA256SUMS
```

Requirements: `glib-compile-schemas` (`libglib2.0-dev-bin` on Debian/Ubuntu, `glib2` on
Fedora/Arch, `glib2-tools` on openSUSE). `cargo` is only needed for `--from-source`.

> **Wayland**: log out and back in after installing, or after changing
> `extension.js` / `lib/weatherHelpers.js` — GNOME Shell caches loaded ES modules, so
> disable/enable only reloads CSS.

### Uninstall

```bash
bash tools/uninstall.sh
```

Your config (`~/.config/simple-weather-rs`) and cache (`~/.cache/simple-weather-rs`)
are preserved.

## Configuration

Everything is available in the Preferences window (gear icon in the popover). You can
also edit `~/.config/simple-weather-rs/config.json` directly:

```json
{
  "city": "New York",
  "latitude": 40.7128,
  "longitude": -74.006,
  "timezone": "America/New_York",
  "provider": "open-meteo"
}
```

Open-Meteo works out of the box with no API key required. The built-in default is Beijing (`39.9042, 116.4074`); set your own location under
**Location & Data Source**, or run `weatherctl auto-locate --apply`.

### QWeather API key

1. Sign in at [console.qweather.com](https://console.qweather.com/).
2. **Project Management → Create project**, choose the free subscription.
3. **Create credential → API KEY** (not JWT).
4. Copy your dedicated **API Host** from **Settings** (shaped like
   `xxxxxx.re.qweatherapi.com`, without `https://`).
5. Paste both into Preferences, or write them without exposing the key in process
   arguments:

   ```bash
   weatherctl set-config --provider qweather \
     --qweather-host your-api-host.qweatherapi.com --qweather-key-stdin
   ```

## CLI

```
weatherctl fetch [--force] [--locate] [--no-notify] [--lang zh|en] [--max-age-secs N] [--json]
weatherctl status [--json | --format text|json|waybar] [--lang zh|en]
weatherctl doctor [--json]
weatherctl search-city <QUERY> [--lang zh|en] [--json]
weatherctl auto-locate [--apply] [--fetch] [--lang zh|en] [--json]
weatherctl locations <list | save-current | add | remove | select> [...]
weatherctl check-alerts [--json] [--send] [--force-test] [--lang zh|en]
weatherctl get-config | check-config
weatherctl set-config [...]
weatherctl --version
```

`weatherctl doctor --json` reports the current QWeather quota usage.
`weatherctl` also builds and runs natively on macOS and Windows (native config/cache directories and OS notifications), and `weatherctl status --format waybar` emits Waybar-compatible JSON (`text`, `alt`, `tooltip`, `class`) for Hyprland / Sway / Niri / SketchyBar setups.

## Privacy

No telemetry, no analytics, no tracking. Your API keys and coordinates stay in
`~/.config/simple-weather-rs/config.json` (mode `0600`) and are never uploaded.
Outbound requests go only to:

| Service | Purpose | Licence |
|---|---|---|
| [Open-Meteo](https://open-meteo.com/) | weather + air quality | CC BY 4.0 |
| [QWeather / 和风天气](https://www.qweather.com/) | optional provider | — |
| [NMC / 中央气象台](https://www.nmc.cn/) | surface-station calibration (mainland China) | — |
| [OpenStreetMap Nominatim](https://nominatim.org/) | geocoding | ODbL |
| `myip.ipip.net` / `ipwho.is` | IP geolocation for `auto-locate` only | — |

## Credits

- [SimpleWeather](https://github.com/romanlefler/SimpleWeather) by Roman Lefler
  (GPL-3.0-or-later) — adapted provider and condition mapping logic.
- [Meteocons](https://github.com/basmilius/weather-icons) by Bas Milius (MIT) —
  bundled SVG weather icons.

See [NOTICE](NOTICE) for full attributions.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
node tests/test_extension.mjs
node tests/test_standards.mjs
bash tools/verify.sh --quick   # offline unit + CLI + GSettings/icon + pack parity
bash tools/verify.sh --live    # adds live provider and systemd/GNOME checks
```

See [CONTRIBUTING.md](CONTRIBUTING.md) and [CHANGELOG.md](CHANGELOG.md).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).
