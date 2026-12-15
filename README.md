# Endcord Phoenix

> **Work in Progress** — Endcord Phoenix is under active development. No public release has been published yet, and Discord Phoenix updates frequently.

A native, privacy-focused mod for Discord's Rust/GPUI desktop client (**Discord Phoenix**). Written in Rust with a sandboxed QuickJS plugin runtime, native in-Discord User Settings pages, and a built-in Discord telemetry blocker. Licensed under **GPL-3.0-or-later**.

## Platform Status

| Platform | Status |
|---|---|
| **Linux (x86-64)** | Working — full hooks, 67 built-in plugins, native settings UI, telemetry blocker, launcher (`--install`) |
| **Windows (x86-64)** | Working — full hooks, 67 built-in plugins, native settings UI, launcher (final testing in progress) |
| **macOS** | Not supported yet (blocked by hardened runtime; see [docs/PLATFORMS.md](docs/PLATFORMS.md)) |
| **Android / iOS** | Binary scanner only, no installer |

## What's Inside

- **Native Settings UI** — integrates directly into Discord's own User Settings sidebar (`Endcord`, `Plugins`, `Updater`, and `Custom Profile` when enabled) using Discord's own GPUI components.
- **67 Built-in Plugins** — isolated QuickJS runtimes with explicit permissions, memory/time limits, and zero access to your Discord token or cookies.
- **Privacy First** — blocks Discord's native `/science`, `/metrics`, `/track`, `/analytics`, crash-reporting, and Sentry requests before any socket opens, strips tracking query parameters from opened links, and supports an optional offline mode.
- **Crash Guard & Signed Updates** — per-feature crash isolation disables a broken hook instead of crashing Discord; releases are verified against offline ECDSA P-256 keys (`SHA256SUMS.sig`).

## Building from Source

Requires Rust 1.88+ and a C compiler (for QuickJS).

```bash
cargo test --workspace
cargo build --release -p endcord-launcher -p endcord-loader
```

- **Linux:**
  ```bash
  target/release/endcord-launch --install
  target/release/endcord-launch --restart
  ```
- **Windows:**
  ```powershell
  target\release\endcord-launch.exe --restart --dll target\release\endcord.dll
  ```
- **Check a Discord Phoenix build before running:**
  ```bash
  target/release/endcord-check /path/to/discord-phoenix
  ```

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — system overview
- [docs/PLATFORMS.md](docs/PLATFORMS.md) — platform support details
- [docs/PLUGINS.md](docs/PLUGINS.md) — built-in plugin list
- [docs/RELEASING.md](docs/RELEASING.md) — release and offline signing guide
