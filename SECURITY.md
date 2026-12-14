# Security Policy

## Supported versions

| Version | Supported |
|---|---|
| 0.1.x | ✅ |

## Reporting a vulnerability

Please **do not** open a public issue for security problems.

Use GitHub's private vulnerability reporting:
**Security → Report a vulnerability** on
https://github.com/TengJoe/simple-weather-rs/security

Include:

- Affected version (`weatherctl --version`) and distro / GNOME Shell version
- Reproduction steps or a proof of concept
- Impact assessment if known

You can expect an acknowledgement within 7 days. Please allow up to 90 days for a fix
before public disclosure.

## Handling your own credentials

- Your QWeather API key and host are stored **only** in
  `~/.config/simple-weather-rs/config.json` (mode `0600`). They are never uploaded.
- **Never paste `config.json` contents, API keys or tokens into an issue, pull request
  or log.** When sharing logs, redact them first.
- Prefer `--qweather-key-stdin` over `--qweather-key` so the key does not appear in
  process arguments.
- If a key leaks, revoke it immediately in the QWeather console and generate a new one.
  A deleted key returns `401` at once.
- The backend writes no telemetry. Outbound requests go only to the weather, geocoding
  and IP-geolocation providers described in the README.
