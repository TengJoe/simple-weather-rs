# Contributing

Thanks for your interest in SimpleWeather RS.

## Development setup

Requirements:

- Rust (stable) with `cargo`
- `glib-compile-schemas` (`libglib2.0-dev-bin` on Debian/Ubuntu, `glib2` on Fedora/Arch)
- `gnome-extensions` (from `gnome-shell-extension-prefs` / `gnome-shell`)
- Node.js 20+ (for the JavaScript test suites)
- A GNOME Shell 46–51 session for manual testing

```bash
git clone https://github.com/TengJoe/simple-weather-rs
cd simple-weather-rs
bash tools/install.sh          # build, install backend + extension, enable timer
```

On Wayland, log out and back in after installing or after changing `extension.js` /
`extension/lib/weatherHelpers.js` — GNOME Shell caches loaded ES modules, so
disable/enable only reloads CSS.

## Verification

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
node tests/test_extension.mjs
node tests/test_standards.mjs
bash tools/verify.sh --quick   # offline end-to-end checks
bash tools/verify.sh --live    # adds live provider + systemd/GNOME checks
```

`tools/verify.sh` compares the repository against the deployed extension, so run
`tools/install.sh` first (or expect the deployed-parity step to fail).

## Code guidelines

- **Rust**: keep the dependency set minimal (currently `chrono`, `serde`,
  `serde_json`, `ureq`). No blocking I/O in the extension.
- **GJS**: no synchronous network or blocking I/O on the main loop — use
  `Gio.Subprocess` asynchronously. Release resources and disconnect signals in
  `disable()`.
- **St CSS limits**: `background-gradient-direction` accepts only `horizontal`
  and `vertical`; angled gradients crash libst. No `backdrop-filter`, `grid`,
  `gap` or `line-height`.
- **Cairo via GJS** uses camelCase (`setLineWidth`, `setSourceRGBA`, …) and every
  context obtained from `get_context()` must be released with `$dispose()`.
- `tests/test_standards.mjs` encodes EGO review rules; keep it passing.

## Privacy

Never commit API keys, tokens or personal coordinates. QWeather credentials belong
only in the local `~/.config/simple-weather-rs/config.json`.

## Pull requests

1. Fork and create a topic branch.
2. Make sure all checks above pass.
3. Update `CHANGELOG.md` under an "Unreleased" heading.
4. Keep `README.md` and `README.zh-CN.md` in sync when changing user-facing behaviour.

## License

By contributing you agree that your contributions are licensed under
GPL-3.0-or-later.
