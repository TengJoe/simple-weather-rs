# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-12

First public release.

### Added

- **Zero-resident Rust backend** (`weatherctl`): systemd user `oneshot` timer fetches
  weather into `~/.cache/simple-weather-rs/weather.json` and exits — no resident process.
- **Providers**:
  - Open-Meteo (default, no API key required).
  - QWeather / 和风天气 (optional, bring your own API key and host).
  - NMC / 中央气象台 surface-station calibration for mainland China: matches the nearest
    station within 0.65°, rejects `9999` sentinels and observations older than 3 hours,
    then corrects current temperature / feels-like / humidity / wind and smoothly decays
    the model bias across the next 7 hourly points.
- **QWeather monthly quota circuit breaker**: local per-calendar-month counter (Beijing
  time) persisted at `~/.cache/simple-weather-rs/qweather_quota.json`. At the limit
  (default 40,000) all QWeather HTTP requests are physically blocked and the backend
  falls back to the free Open-Meteo · NMC path with one notification.
- **GNOME Shell 46–51 extension**:
  - Top-bar indicator and popover with a 2×2 cross-aligned grid (Hero | Hourly /
    Metrics | Forecast) that degrades to a single column when sections are disabled.
  - Metric rows with gauge bars; hourly trend with Cairo-drawn temperature sparkline;
    7-day forecast with temperature range bars.
  - Bilingual UI (`Auto` / `简体中文` / `English`), Meteocons SVG icons.
  - Official weather warning banner plus five automatic alert categories
    (`severe`, `rain`, `wind`, `air`, `temp_drop`) with cooldown.
  - Motion gated by the system "reduce motion" / animation settings.
  - Top-bar text follows the system font; popover body is pinned at 14px so a large
    system font cannot overflow the two-column grid.
- **Clickable notifications**: the extension exports the D-Bus interface
  `io.github.simpleweatherrs.Extension` (`Notify`, `OpenPopover`) so clicking a weather
  notification opens the popover instead of merely dismissing it.
- **CLI**: `fetch`, `status`, `doctor`, `search-city`, `auto-locate`, `locations`,
  `check-alerts`, `get-config`, `check-config`, `set-config`, `--version`.
- **Preferences UI** (Libadwaita): location, provider, panel & display, units, language,
  alerts, saved locations.
- **Test suite**: 54 Rust tests plus 1,106 JavaScript assertions covering EGO guidelines,
  the WMO 4677 code table, WCAG 2.1 AA contrast, NIST / EPA / WHO thresholds, BLNS fuzzing
  and OWASP SSRF / CRLF / path-traversal injection.
- **CI**: GitHub Actions for fmt / clippy / test / JS / schema compilation, plus a tagged
  release workflow building static `x86_64` and `aarch64` musl binaries, the extension
  zip and `SHA256SUMS.txt`.

### Security

- QWeather API keys are stored only in the local `0600` `config.json` and are never
  committed. `--qweather-key-stdin` avoids exposing the key in process arguments.
- `--qweather-host` is validated against SSRF, CRLF injection and path traversal before
  use.
- Config writes are atomic and enforce `0600` permissions.

[0.1.0]: https://github.com/TengJoe/simple-weather-rs/releases/tag/v0.1.0
