# Changelog

## Unreleased

What the `architecture` branch adds over `main` (420c8b8).

### New

- Starter packs under Profiles on the Plugins page: Popular, Privacy and Streaming turn on their plugins with one
  press. A fresh install is pointed at them.
- Turkish. Language under General translates every page and the plugins' settings; the sidebar follows after a
  relaunch.
- Seven plugins from Endcord: RemindMe, MoreCommands, CustomCommands, Moyai, PingNotifications, PolishWording and
  VoiceJoinMessages.
- Install a plugin from a copied link, and update plugins that came that way.
- Plugin profiles, settings snapshots you can restore, and Copy diagnostics for bug reports.
- `endcord-check` lists what works on a Discord build and what a failure turns off.
- Linux and macOS: the loader runs in report-only mode. The scanner reads ELF and Mach-O, x86-64 and ARM64, and ARM64
  hooks install. See [PLATFORMS.md](docs/PLATFORMS.md).

### Updates

- Files are downloaded one by one and installed only if each matches `SHA256SUMS` and is a whole x86-64 binary.
- Go back to the version before the last update, from the Updater page or `endcord-launch --rollback`. An update that
  keeps ending early, even with plugins held back, is undone on its own.
- Signed updates: once release keys are set up ([RELEASING.md](docs/RELEASING.md)), nothing is installed unless
  `SHA256SUMS` is signed, and the signature covers the version.
- A Safety section on the Updater page says what was checked, and "waiting" for what wasn't yet.

### When something goes wrong

- A crash in one of Endcord's hooks turns that feature off on that Discord build until you turn it back on.
- Three starts in a row that end early make the next one run with plugins off, and the Endcord page names the plugins
  turned on since Discord last stayed up.
- A Discord build that moves the gateway handler loses gateway events only; the pages and the rest keep working.
- One bad value in `config.json` no longer turns every plugin off.

### Plugins

- Each plugin runs in its own JavaScript runtime with its own time and memory limits, and reaches only what it
  declares in `permissions`. Storage is capped, requests are rationed per plugin, and secrets are redacted from logs.
- `minEndcord`, `platforms`, `conflicts` and `warning` in a plugin's definition; `ctx.platform`,
  `ctx.endcordVersion` and `ctx.language` at runtime.
- Diagnostics name the plugins slowest to start, largest and longest running.

### Faster

- Discord waits only for the plugins that are on; the rest load a second later.
