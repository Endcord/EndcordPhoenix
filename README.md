# Endcord Phoenix

Endcord for Discord's native desktop client, Phoenix (Rust and GPUI). A loader written in Rust goes into Discord, runs
JavaScript plugins, and adds Endcord's pages to Discord's own User Settings. Original code under GPL-3.0-or-later: fork
it, and keep your fork open.

Endcord includes a native loader, gateway hook, settings pages and 123 built-in plugins. Native features are checked
against each Phoenix build. Plugins can use observed client state, live gateway events, supported request hooks, native
message-menu rows and plugin settings tabs. Custom Profile alone can use the approved signed-in profiles API;
third-party HTTPS destinations require source and host approval.

| Platform | State |
|---|---|
| Windows | x86-64: hooks, plugins and the settings pages |
| Linux | x86-64: hooks, plugins and the settings pages |
| macOS, Android, iOS | Set aside for now. Not built or supported in this release. |

[PLATFORMS.md](docs/PLATFORMS.md) has the details.

Endcord Phoenix is not a port of [Endcord](https://endcord.com). Phoenix is compiled Rust with no JavaScript engine and
no CSS, so plugins that patch Discord's scripts have nothing to attach to. Features are re-implemented here one at a
time, and Endcord keeps running on the web client.

## Layout

| Path | What |
|---|---|
| `crates/runtime` | The plugin engine: a QuickJS runtime per plugin with its own time and memory limits, the permissions it declares, the `endcord` API, and `StandIn`, a fake client for tests |
| `crates/sigscan` | Finds code in a client build (PE, ELF or Mach-O; x86-64 or ARM64) by the strings it uses and the calls it makes, never by fixed offsets. `cargo run --release --example anchors -- <exe> <text>...` reports what a locator would match |
| `crates/hook` | Inline and call-site hooks for x86-64 on Windows and Linux. A function's first instructions move to a trampoline and a jump to the detour takes their place; a call-site hook routes one call through a near stub |
| `crates/loader` | `endcord.dll`, loaded into Discord. Finds its code, hooks the gateway, runs the engine and draws Endcord's settings pages |
| `crates/launcher` | Installs updates, then starts Discord with the loader. `endcord-launch` is the CLI |
| `crates/common` | What the loader and the launcher share: config, status, updates, the built-in plugins, and the content of Endcord's pages |
| `plugins/` | The 123 built-in plugins, as plain JS |
| `manifests/phoenix.json` | The locators the loader resolves in a build |
| `types/endcord.d.ts` | The plugin API |

Docs:

- [ARCHITECTURE.md](docs/ARCHITECTURE.md): how the pieces fit together
- [PLATFORMS.md](docs/PLATFORMS.md): what works on Windows and Linux, and what is set aside
- [PLUGINS.md](docs/PLUGINS.md): every built-in plugin and how it differs from Endcord's
- [PLUGIN-SDK.md](docs/PLUGIN-SDK.md): write and bundle TypeScript plugins
- [PLUGIN-UI.md](docs/PLUGIN-UI.md): declarative plugin settings pages
- [SETTINGS-PAGE.md](docs/SETTINGS-PAGE.md): how the pages are drawn inside Discord, and a live-test checklist
- [PROFILES-MIRROR.md](docs/PROFILES-MIRROR.md): the copy of #profiles that CustomProfile reads
- [ROADMAP.md](docs/ROADMAP.md): what the client turned out to be, and what comes next
- [RELEASING.md](docs/RELEASING.md): publishing a release, and signing it
- [TESTING.md](docs/TESTING.md): automated checks and the live release checklist
- [CHANGELOG.md](CHANGELOG.md): what changed
- [HOOKING-NOTES.md](docs/HOOKING-NOTES.md): finding the gateway and HTTP functions in a build
- [CONTRIBUTING.md](CONTRIBUTING.md): building, testing and sending a change
- [SECURITY.md](SECURITY.md): reporting a security problem
- [PRIVACY_POLICY.md](PRIVACY_POLICY.md): what Endcord sends over the network
- [docs/PLUGIN-CATALOG.md](docs/PLUGIN-CATALOG.md): offline signed plugin install, update and rollback

## A plugin

```js
export default definePlugin({
    apiVersion: 2,
    name: "Quiet Typing",
    description: "Nobody shows as typing",
    authors: [{ name: "rootpoi" }],
    permissions: ["gateway-write"],
    start(ctx) {
        ctx.gateway.intercept("TYPING_START", () => null);
    }
});
```

The plugin bridge does not expose authorization headers or Discord credentials through `ctx.net.fetch`. Structured
plugin-facing data is filtered, but message text can still contain personal information. Direct Discord requests are
restricted to the built-in Custom Profile with explicit opt-in. API version 2 grants only declared capabilities; version 1 retains its legacy grants. Third-party code requires
approval of its exact source before evaluation, and its declared permissions must then be approved before it starts.

## Build and run

You need Rust 1.88 or newer and a C compiler for QuickJS: the MSVC build tools on Windows, gcc or clang on Linux.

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

To build and launch on Linux x86-64, use a C compiler for QuickJS:

```
cargo build --release -p endcord-launcher -p endcord-loader
target/release/endcord-launch --exe /path/to/discord-phoenix
```

### Automated Phoenix compatibility

The [Phoenix compatibility workflow](.github/workflows/phoenix-compat.yml) pins the official Stable, PTB and Canary
packages for Windows and Linux x86-64 every three hours. Pushes to `main` or `architecture` check the triggering
commit. Each run publishes `phoenix-pins.json` with the exact versions and package hashes. Pass that JSON to the
manual workflow to replay the matrix without substituting newer builds. A missing upstream package is a failure.
Reports verify the package, executable architecture, checker revision and each native locator.

Run a local scan (Canary/Linux by default) with Bash, Cargo, curl, Python 3, jq, Brotli, tar and sha256sum:

```sh
cargo build --locked --release -p endcord-loader --bin endcord-check
tools/phoenix-compat/check.sh manifest > phoenix-manifest.json
tools/phoenix-compat/check.sh scan target/release/endcord-check phoenix-manifest.json phoenix-compat.json
jq -r -f tools/phoenix-compat/summary.jq phoenix-compat.json
```

## Settings

There is no separate Endcord window. Discord's User Settings sidebar gets an "Endcord Settings" group, above the Nitro
section unless you move it, with an icon from Discord's own set on each row. Each page is laid out like Discord's own
settings: a header with the page's buttons, then sections of cards.

| Page | What it has |
|---|---|
| Endcord | The version, a problem line when something is wrong, and Relaunch Discord. Cards for a start that runs with plugins held back, what a crash turned off and plugins in trouble. General: Start with Windows, Start minimized, where the Endcord group goes in the sidebar, the Endcord and Plugins folders, installing a plugin from a copied link and updating such plugins. Privacy: telemetry blocking, link cleaning, offline mode, session-only plugin network activity by host with clear, per-plugin storage sizes and confirmed cleanup of storage, logs and old backups. Developer: debug logging, the crash probe, the log, reload plugins, clear cache, preview and copy diagnostics for a bug report, and what this start cost. Troubleshooting: safe mode and plugin switch snapshots to restore. About: the Endcord server, the source code, and whether this Discord build was tested |
| Plugins | Filter by status, search or tag. Review warnings, source, permissions and exact external hosts. Plugins can lay out local settings pages with validated nodes, drafts, multiline and masked password fields. |
| Custom Profile (while CustomProfile is on) | CustomProfile's editor: names, pictures, profile colours (a colour picker with an eyedropper), decorations, effects and nameplates picked by name, the display name's font and effect, and badges with their icons. Save, Share with other Endcord users, and Join the Endcord server |
| Updater | Check for updates, Update automatically, Include pre-releases, the last check, What's new, Go back to the version before the last update, and a Safety section: whether updates are signed, whether the installed files still match the update that put them in, and whether a version is kept to go back to. Each says "waiting" until something has checked it |

Every control writes a file under `%APPDATA%\EndcordPhoenix` on Windows or `~/.local/share/EndcordPhoenix` on Linux,
and the loader applies it within a second, so editing those files by hand works the same.

Where the rows go is worked out from the shape of each build's code (`crates/loader/src/settings_map.rs`) and cached,
so a new Phoenix build is mapped again without new addresses. The pages draw with 29 of Discord's own UI functions,
found on each build by their code and used only if that code is still exactly what was measured, addresses aside. If
one changed, the rows open Endcord's folder instead of drawing with it. `ENDCORD_SIDEBAR=0` leaves the sidebar alone,
and `ENDCORD_NATIVE_PAGE=0` keeps the pages out.

If Discord crashes inside one of Endcord's hooks, that hook stays off on that Discord build from the next start, and
the Endcord page says so with a button to turn it back on. A new Endcord version tries it again. If Discord closes
early three starts in a row for any other reason, the next start runs with plugins off and the Endcord page names the
ones turned on since it last stayed up.

## Portable preference backup

Close Discord before importing. From the launcher, export a new file, preview its changes on another installation, and import:

```sh
endcord-launch --export-backup endcord-preferences.json
endcord-launch --preview-backup endcord-preferences.json
endcord-launch --import-backup endcord-preferences.json
```

Import shows the changes and requires typing `IMPORT`; it saves an undo file under `preference-backups/` before writing. Import that undo file the same way to revert the preferences. Use `--home <directory>` for an alternate Endcord data folder. Existing export files are never overwritten.

The versioned JSON contains built-in plugin switches, sidebar position and a reviewed set of safe boolean, bounded integer and fixed-choice plugin options. It never contains private IDs, message/storage files, arbitrary text, profile data, URLs, plugin code or permission approvals. Other settings and third-party plugins stay local and unchanged. This is a local transfer format, not a full data clone, cloud sync or Equicord/Vencord import.

## Releases and updates

Pushing a tag `vX.Y.Z` that matches the workspace version runs the release workflow. The Windows ZIP and Linux tarball
are built and checked against official Stable and PTB Phoenix packages before GitHub creates a draft release.
The maintainer signs the checksums offline before publishing. See [RELEASING.md](docs/RELEASING.md).

The updater verifies the release signature and checks each downloaded binary against the signed `SHA256SUMS`.
With automatic updates enabled (off by default for new configurations), it looks for a newer release at most once an
hour (ten minutes after a failed check), before it starts Discord. It puts the new files in place so Discord starts on the new version, and removes the
`endcord.exe` and `WebView2Loader.dll` an older release left behind. A build from source (`target\debug`,
`target\release`) never updates itself.

The files an update replaced are kept. "Go back" on the Updater page (or `endcord-launch --rollback`) puts them back
and restarts Discord, and the skipped version isn't offered again. Update automatically turns off until you turn it
back on. An update that keeps ending early, even with
plugins held back, and never stayed up since it went in, is undone the same way on its own.
