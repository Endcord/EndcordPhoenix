# Endcord Phoenix

Endcord for Discord's native desktop client, Phoenix (Rust and GPUI). A loader written in Rust goes into Discord, runs
JavaScript plugins, and adds Endcord's pages to Discord's own User Settings. Original code under GPL-3.0-or-later: fork
it, and keep your fork open.

The loader, the gateway hook, the settings pages and 66 built-in plugins work against the real Phoenix build. Plugins
reach gateway events, the messages you send, your typing, your voice state, the names of files you send, the profiles
you open, users' fields and the pictures Phoenix loads. A general HTTP hook is the main piece still missing.

| Platform | State |
|---|---|
| Windows | Works: hooks, plugins and the settings pages |
| Linux | Loads with `LD_PRELOAD`, runs plugins that need no hooks and reports what it finds. Hooks wait until they're measured on a Linux build |
| macOS | Same as Linux where the build allows a preloaded library; Phoenix's hardened runtime doesn't, and Endcord doesn't re-sign Discord |
| Android, iOS | The scanner reads their binaries (ELF, Mach-O, ARM64). Endcord doesn't patch or re-sign Discord's apps, so there's no installer |

[PLATFORMS.md](docs/PLATFORMS.md) has the details.

Endcord Phoenix is not a port of [Endcord](https://endcord.com). Phoenix is compiled Rust with no JavaScript engine and
no CSS, so plugins that patch Discord's scripts have nothing to attach to. Features are re-implemented here one at a
time, and Endcord keeps running on the web client.

## Layout

| Path | What |
|---|---|
| `crates/runtime` | The plugin engine: a QuickJS runtime per plugin with its own time and memory limits, the permissions it declares, the `endcord` API, and `StandIn`, a fake client for tests |
| `crates/sigscan` | Finds code in a client build (PE, ELF or Mach-O; x86-64 or ARM64) by the strings it uses and the calls it makes, never by fixed offsets. `cargo run --release --example anchors -- <exe> <text>...` reports what a locator would match |
| `crates/hook` | Inline hooks, x86-64 and ARM64, on Windows, Linux and macOS. A function's first instructions move to a trampoline and a jump to the detour takes their place |
| `crates/loader` | `endcord.dll`, loaded into Discord. Finds its code, hooks the gateway, runs the engine and draws Endcord's settings pages |
| `crates/launcher` | Installs updates, then starts Discord with the loader. `endcord-launch` is the CLI |
| `crates/common` | What the loader and the launcher share: config, status, updates, the built-in plugins, and the content of Endcord's pages |
| `plugins/` | The 66 built-in plugins, as plain JS |
| `manifests/phoenix.json` | The locators the loader resolves in a build |
| `types/endcord.d.ts` | The plugin API |

Docs:

- [ARCHITECTURE.md](docs/ARCHITECTURE.md): how the pieces fit together
- [PLUGINS.md](docs/PLUGINS.md): every built-in plugin and how it differs from Endcord's
- [SETTINGS-PAGE.md](docs/SETTINGS-PAGE.md): how the pages are drawn inside Discord, and a live-test checklist
- [PROFILES-MIRROR.md](docs/PROFILES-MIRROR.md): the copy of #profiles that CustomProfile reads
- [ROADMAP.md](docs/ROADMAP.md): what the client turned out to be, and what comes next
- [RELEASING.md](docs/RELEASING.md): publishing a release, and signing it
- [CHANGELOG.md](CHANGELOG.md): what changed
- [HOOKING-NOTES.md](docs/HOOKING-NOTES.md): finding the gateway and HTTP functions in a build

## A plugin

```js
export default definePlugin({
    name: "Quiet Typing",
    description: "Nobody shows as typing",
    authors: [{ name: "rootpoi" }],
    permissions: ["gateway"],
    start(ctx) {
        ctx.gateway.intercept("TYPING_START", () => null);
    }
});
```

Plugins never see your token. Events and requests reach them without headers, and `ctx.net.fetch` never carries
Discord's cookies or credentials. A plugin gets only the permissions it declares, and its settings list them.

## Build and run

You need Rust 1.88 or newer and, on Windows, the MSVC build tools (QuickJS is C).

```
cargo test --workspace
```

To run it against your own Discord Phoenix on Windows, close Discord first, then:

```
cargo build --release -p endcord-launcher -p endcord-loader
target\release\endcord-launch --restart --dll target\release\endcord.dll
```

`endcord-launch` prints what the loader found and hooked. `--plain` starts Discord without Endcord, `--no-update` skips
the update check once, and `--dry-run` checks a build in a Discord that never runs. After a Discord update,
`endcord-check` (or `endcord-check <Discord.exe>`) runs every lookup against the build and lists what still works and
what a failure turns off.

On Linux and macOS it loads in report-only mode (see [PLATFORMS.md](docs/PLATFORMS.md)), with a C compiler for QuickJS:

```
cargo build --release -p endcord-launcher -p endcord-loader
target/release/endcord-launch --exe /path/to/discord-phoenix
```

## Settings

There is no separate Endcord window. Discord's User Settings sidebar gets an "Endcord Settings" group, above the Nitro
section unless you move it, with an icon from Discord's own set on each row. Each page is laid out like Discord's own
settings: a header card with the page's buttons, then sections of cards.

| Page | What it has |
|---|---|
| Endcord | The version, a problem line when something is wrong, and Relaunch Discord. Cards for a start that runs with plugins held back, what a crash turned off and plugins in trouble. General: Start with Windows, Start minimized, where the Endcord group goes in the sidebar, the language (English or Turkish), the Endcord and Plugins folders, installing a plugin from a copied link and updating such plugins. Developer: debug logging, the crash probe, the log, reload plugins, clear cache, copy diagnostics for a bug report, and what this start cost. Troubleshooting: safe mode and settings snapshots to restore. About: the Endcord server, the source code, and whether this Discord build was tested |
| Plugins | Counts that filter the list, a search, Show and tag filters, then a card per plugin, two to a row, with its POPULAR, NEW, YOURS or RISKY tag, a settings gear and its switch. The gear opens the plugin's settings in a panel over the cards. Profiles under the cards save and switch sets of plugins, and three starter packs (Popular, Privacy, Streaming) turn on a set with one press. Your own plugins go in the Plugins folder |
| Custom Profile (while CustomProfile is on) | CustomProfile's editor: names, pictures, profile colours (a colour picker with an eyedropper), decorations, effects and nameplates picked by name, the display name's font and effect, and badges with their icons. Save, Share with other Endcord users, and Join the Endcord server |
| Updater | Check for updates, Update automatically, Include pre-releases, the last check, What's new, Go back to the version before the last update, and a Safety section: whether updates are signed, whether the installed files still match the update that put them in, and whether a version is kept to go back to. Each says "waiting" until something has checked it |

Every control writes a file under `%APPDATA%\EndcordPhoenix` and the loader applies it within a second, so editing
those files by hand works the same.

Where the rows go is worked out from the shape of each build's code (`crates/loader/src/settings_map.rs`) and cached,
so a new Phoenix build is mapped again without new addresses. The pages draw with 29 of Discord's own UI functions,
found on each build by their code and used only if that code is still exactly what was measured, addresses aside. If
one changed, the rows open Endcord's folder instead of drawing with it. `ENDCORD_SIDEBAR=0` leaves the sidebar alone,
and `ENDCORD_NATIVE_PAGE=0` keeps the pages out.

If Discord crashes inside one of Endcord's hooks, that hook stays off on that Discord build from the next start, and
the Endcord page says so with a button to turn it back on. A new Endcord version tries it again. If Discord closes
early three starts in a row for any other reason, the next start runs with plugins off and the Endcord page names the
ones turned on since it last stayed up.

## Releases and updates

Pushing a tag `vX.Y.Z` that matches the workspace version runs `.github/workflows/release.yml`. It tests, builds, and
publishes `endcord.dll`, `endcord-launch.exe`, `endcord-start.exe` (the windowless starter that Start with Windows
runs) and `endcord-check.exe`, a zip of them for a manual install, and `SHA256SUMS`.

`endcord-launch` downloads the files over WinHTTP and installs them only if each matches its hash in `SHA256SUMS` and
is a whole x86-64 binary of the right kind, and, once release keys are pinned, only if `SHA256SUMS` is signed by one
([RELEASING.md](docs/RELEASING.md)). With updates on (the default), it looks for a newer release at most once an
hour (ten minutes after a failed check), before it starts Discord. It puts the new files in place so Discord starts on the new version, and removes the
`endcord.exe` and `WebView2Loader.dll` an older release left behind. A build from source (`target\debug`,
`target\release`) never updates itself.

The files an update replaced are kept. "Go back" on the Updater page (or `endcord-launch --rollback`) puts them back
and restarts Discord, and the skipped version isn't offered again. Update automatically turns off until you turn it
back on. An update that keeps ending early, even with
plugins held back, and never stayed up since it went in, is undone the same way on its own.
