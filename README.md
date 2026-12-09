# Endcord Phoenix

Endcord for Discord's native desktop client (Rust + GPUI, codename Phoenix). Original code under
GPL-3.0-or-later: fork it, and keep your fork open.

**Status: usable.** The loader, the gateway hook, Endcord's pages in Discord's own settings, and 60 built-in plugins
(Endcord's, rewritten for Phoenix) work against the real Phoenix build. Plugins reach the gateway events, the messages
you send, your typing, your voice state, the names of the files you send, the profiles you open, users' fields and the
pictures Phoenix loads; a general HTTP hook is the main piece still missing. How it
fits together is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), what the client turned out to be and what happens next
in [docs/ROADMAP.md](docs/ROADMAP.md), and every plugin is listed in [docs/PLUGINS.md](docs/PLUGINS.md).

Endcord Phoenix is not a port of [Endcord](https://endcord.com). Phoenix is compiled Rust with no JavaScript engine
and no CSS, so plugins that rewrite Discord's scripts have nothing to attach to; features are re-implemented here one
at a time. Endcord keeps running on the web client.

| Path | What |
|---|---|
| `crates/runtime` | The plugin engine: QuickJS, one context per plugin, time and memory limits, the `endcord` API, and `StandIn`, a fake client for tests |
| `crates/sigscan` | Finds code in a client build by the strings it uses and the calls it makes, never by fixed offsets. `cargo run --release --example anchors -- <exe> <text>...` reports what a locator would match |
| `crates/hook` | x86-64 inline hooks for Windows: the first instructions move to a trampoline, a jump to the detour takes their place |
| `crates/loader` | The `endcord.dll` loaded into Discord: finds its code, hooks the gateway, runs the engine, draws Endcord's settings pages |
| `crates/launcher` | Starts Discord with the loader, and installs updates first. `endcord-launch` is the CLI |
| `crates/common` | The files the loader and the launcher share: config, status, updates, the built-in plugins, and what Endcord's pages in Discord show |
| `plugins/` | The 60 built-in plugins, as plain JS |
| `manifests/phoenix.json` | The locators the loader resolves in a build |
| `types/endcord.d.ts` | The plugin API |

## A plugin

```js
export default definePlugin({
    name: "Quiet Typing",
    description: "Nobody shows as typing",
    authors: [{ name: "rootpoi" }],
    start(ctx) {
        ctx.gateway.intercept("TYPING_START", () => null);
    }
});
```

Plugins never see your token: events and requests reach them without headers, and `ctx.net.fetch` never carries
Discord's cookies or credentials.

## Build and run

Rust 1.85 or newer; on Windows, the MSVC build tools (QuickJS is C).

```
cargo test --workspace
```

To run it against your own Discord Phoenix on Windows — close Phoenix first, then:

```
cargo build --release -p endcord-launcher -p endcord-loader
target\release\endcord-launch --restart --dll target\release\endcord.dll
```

`endcord-launch` prints what the loader found and hooked. `--plain` starts Phoenix without Endcord, `--no-update` skips
the update check once, and `--dry-run` checks a build in a Discord that never runs.

## Settings, inside Discord

There is no separate Endcord window. Discord's own **User Settings** sidebar gets an **Endcord Settings** section with
four tabs, just above Billing and wearing icons from Discord's own set. Each opens its page right there, laid out like Discord's own settings
with its own cards, switches and buttons: a header card with the page's buttons, then sections of cards.

| Page | What it has |
|---|---|
| **Endcord** | The version, how Endcord is doing, **Reload Plugins** and **Relaunch Discord**. **Overview** cards (plugins on, gateway events, updates), **Quick Actions**, **Troubleshooting** (Safe Mode) and **About** |
| **Plugins** | Filters (All, Enabled, Disabled, Popular), then a card per plugin, two to a row: its name, POPULAR / NEW tags, a settings gear and its switch. The gear opens the plugin's settings on their own screen: on/off and pick-one settings as switches, numbers and text with the `settings\<id>.json` they are set in. **Open Folder** to add your own |
| **Custom Profile** (while CustomProfile is on) | CustomProfile's editor: names, pictures, profile colours (a colour picker with an eyedropper), decorations, effects and nameplates picked by name, the display name's font and effect, badges with their icons; **Save**, **Share** and **Join the Endcord server** |
| **Updater** | **Check for Updates**, **Automatically update**, **Include pre-releases**, the last check, and **What's New** |

Every switch writes a file under `%APPDATA%\EndcordPhoenix`, and the loader applies it within a second, so editing those
files by hand works the same.

- **Where the rows go** is worked out from the shape of each build's code (`crates/loader/src/settings_map.rs`) and cached, so a new Phoenix build is mapped again rather than needing new addresses.
- **The pages themselves** are drawn with builders measured on one build. On a build they don't know, a click opens Endcord's folder instead.
- **Switches:** `ENDCORD_SIDEBAR=0` leaves the sidebar alone, and `ENDCORD_NATIVE_PAGE=0` keeps the pages out.

Details and a live-test checklist are in [docs/SETTINGS-PAGE.md](docs/SETTINGS-PAGE.md).

## Releases

Pushing a tag `vX.Y.Z` (matching the workspace version) runs `.github/workflows/release.yml`: it tests, builds, and
publishes `endcord-phoenix-windows-x64.zip` with `endcord.dll`, `endcord-launch.exe` and `endcord-start.exe` (the
windowless starter that Start with Windows runs).

That archive is what `endcord-launch` downloads. When updates are on (the default), it looks for a newer release at most
once an hour, before it starts Discord. It puts the new files in place, so Discord starts on the new version, and
removes the `endcord.exe` and `WebView2Loader.dll` an older release left behind. A build from source
(`target\debug`, `target\release`) never updates itself.
