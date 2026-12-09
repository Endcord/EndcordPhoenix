# Platforms

## Loader and launcher

Only Windows has been run. The Linux and macOS code builds (`cargo check` for `x86_64-unknown-linux-gnu`,
`x86_64-apple-darwin` and `aarch64-apple-darwin`) but nobody has started Phoenix with it yet.

### Windows

Full. `endcord-launch` starts Discord Phoenix suspended, injects `endcord.dll` and calls `endcord_init` before
Discord's main thread runs. The loader resolves the manifest, hooks what it found, runs the plugin engine and the
in-Discord pages, and writes `status.json`. Home: `%APPDATA%\EndcordPhoenix`.

### Linux

Loads, reports, hooks nothing yet. `endcord-launch --exe <Discord Phoenix> [--dll libendcord.so] [--home <dir>]`
starts Discord with `libendcord.so` added to the end of `LD_PRELOAD` and passes `ENDCORD_HOME`; `--plain` starts it
without Endcord. The library's constructor takes itself out of `LD_PRELOAD`, so Discord's child processes start
without it, and starts a thread that:

- reads Discord's executable through `/proc/self/exe` and runs the lookups `endcord-check` runs. Until sigscan reads
  ELF, the report is its parse error.
- writes `status.json` with the state `report-only`.
- runs the plugins with what needs no hooks: settings, storage, timers, logs, and `net.fetch` through `curl`.

Nothing in Discord's memory is read or written. Hooks wait until the calling conventions and offsets are measured on
a real build. Home: `$XDG_DATA_HOME/EndcordPhoenix`, else `~/.local/share/EndcordPhoenix`.

`endcord-check <path>` runs the same lookups against a build on disk, from any OS, once sigscan reads its format.

### macOS

Blocked. Discord Phoenix is signed with the hardened runtime, so dyld ignores `DYLD_INSERT_LIBRARIES` for it, and
Endcord doesn't re-sign or modify Discord. `endcord-launch` says so. With `--exe` it still sets the variable, for a
build that allows it (`com.apple.security.cs.allow-dyld-environment-variables` and
`com.apple.security.cs.disable-library-validation`); there the loader behaves as on Linux and finds the executable
with `_NSGetExecutablePath`. Home: `~/Library/Application Support/EndcordPhoenix`.

### Android and iOS

Not started. A port would reuse what isn't tied to Windows: `running.rs` (engine, plugin folder, status, watch
thread), `scan.rs` and `check.rs` once sigscan reads ARM64 ELF and Mach-O, `net.rs` with a backend for the platform,
and the home from `endcord_common::data_folder`. What it lacks is a way into Discord's process. Android apps fork from
zygote, so `LD_PRELOAD` never reaches them; iOS passes no environment to an App Store app and loads only libraries
signed into it. The usual route is to repackage the APK or re-sign the IPA with the library added. Endcord won't
patch, repackage or re-sign Discord's apps, so a port waits for a way in that leaves Discord's package as it is.
