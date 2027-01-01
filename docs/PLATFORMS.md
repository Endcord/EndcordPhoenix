# Platforms

Endcord Phoenix is built and released for Windows x86-64 and Linux x86-64. Discord Phoenix updates can move functions, so
feature availability still depends on the build; run `endcord-check --full` against it.

## Windows

Full on x86-64. `endcord-launch` starts Discord Phoenix suspended, injects `endcord.dll` and calls `endcord_init`
before Discord's main thread runs. The loader resolves the manifest, hooks what it found, runs the plugin engine and
the in-Discord pages, and writes `status.json`. Run `endcord-launch --install` from the release zip to copy it to
`%LOCALAPPDATA%\Programs\EndcordPhoenix`, add a Start menu shortcut and register it under Apps & Features;
`endcord-launch --uninstall` removes them. `--restart`, `--plain`, `--no-update`, `--check-update`, `--rollback`,
`--reset-guard`, `--minimized`, `--exe`, `--dll` and `--home` work as on Linux. Without `--exe`, it finds the newest
official versioned Phoenix install under `%LOCALAPPDATA%\Discord`, `%LOCALAPPDATA%\DiscordCanary`,
`%LOCALAPPDATA%\DiscordPTB` and `%LOCALAPPDATA%\DiscordDevelopment` (Stable, Canary, PTB, then Development) before
falling back to the older standalone `%LOCALAPPDATA%\DiscordPhoenix\app\Discord.exe`. Start with Windows uses `endcord-start.exe`
at sign-in (the toggle is kept in `config.json`). Home: `%APPDATA%\EndcordPhoenix`; installed programs:
`%LOCALAPPDATA%\Programs\EndcordPhoenix`.

## Linux

Full on x86-64. `endcord-launch` finds Discord Phoenix in common install paths. A Stable install, including
`~/.local/opt/discord-phoenix/bin/discord-phoenix` and versioned Stable under `~/.config/discord`, is preferred over
Canary, PTB and Development `~/.config/discord*/phoenix-*/bin/discord-phoenix` in that order. It also takes
`--exe <path>`, adds `libendcord.so` to the end of `LD_PRELOAD` and passes `ENDCORD_HOME`. `--install`, `--uninstall`,
`--restart`, `--plain`, `--reset-guard`, `--no-update`, `--check-update` and `--rollback` work as on Windows. Set
`ENDCORD_REPORT_ONLY=1` to keep hooks off, or `ENDCORD_NATIVE_PAGE=0` to open Endcord's folder from the sidebar instead
of drawing the in-Discord pages. For official versioned installs, `--restart` only stops processes under the same
channel install root.

The library's constructor takes itself out of `LD_PRELOAD` so Discord's child processes start without it, resolves the
mapped image base via `dl_iterate_phdr`, installs the `sigaction` crash guard (`SIGSEGV`/`SIGBUS`/`SIGILL`/`SIGFPE`)
and all manifest/settings/native-page/GPUI-keyboard hooks (Wayland and X11, plus the F8 hide toggle) before `main` runs,
and starts the plugin runtime with settings, storage, timers, logs, gateway events/rewrites, `net.fetch` through `curl`,
desktop notifications (`notify-send`), clipboard (`wl-copy`/`wl-paste`, `xclip`, `xsel`), links (`xdg-open`), cached
sounds (`pw-play`, `paplay`, `ffplay`, `mpv`), and auto-updates from GitHub releases. The Windows-only window-title
and pet overlays don't have a Linux counterpart yet. Home:
`$XDG_DATA_HOME/EndcordPhoenix`, else `~/.local/share/EndcordPhoenix`.

Run `endcord-check --full <path>` with the checker built for the target platform. It reads both ELF and PE images, so a
Linux build can also check a Windows `Discord.exe`. The release workflow checks official Windows and Linux Stable and PTB
packages. Canary has a separate early-warning workflow.

## Later

macOS, Android and iOS are set aside for now. The scanner and hook crates still contain ELF/Mach-O and AArch64 code
from earlier work, but they aren't built for release, tested by CI, or supported yet. macOS also needs a way past
Discord's hardened runtime, and the mobile apps need a way in that doesn't repackage or re-sign Discord.

## Binary formats and hooking

`Image::parse` reads PE and ELF images: Windows x86-64 and Linux x86-64 in release, with Mach-O and AArch64 parsers
kept for the deferred platforms. Locators combine strings, panic source paths and call shapes; they never use fixed
addresses.

- Windows x86-64: functions come from the exception table, with leaf guesses for tiny functions. Hooks use the inline
  trampoline planner in `crates/hook`.
- Linux x86-64: functions come from `.eh_frame_hdr` (or a scan of `.eh_frame`). ELF relative relocations are applied
  when reading from disk. Hooks use the Unix trampoline installer; code pages are patched through a read-write-execute
  window and end read-execute.

The locators run against each build at startup and are cached by build fingerprint. A locator that misses disables only
its feature; a build where nothing resolves runs without Endcord.
