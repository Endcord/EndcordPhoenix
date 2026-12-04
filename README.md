# Endcord Native

Endcord for Discord's native desktop client (Rust + GPUI, codename Phoenix). Original code under
GPL-3.0-or-later: fork it, and keep your fork open.

**Status: usable.** The loader, the gateway hook, the control panel, and 50 built-in plugins
work against the real Phoenix build. The HTTP hook (outgoing request rewriting) is the main piece still missing. How it
fits together is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), what the client turned out to be and what happens next
in [docs/ROADMAP.md](docs/ROADMAP.md), and every plugin is listed in [docs/PLUGINS.md](docs/PLUGINS.md).

Endcord Native is not a port of [Endcord](https://endcord.com). Phoenix is compiled Rust with no JavaScript engine
and no CSS, so plugins that rewrite Discord's scripts have nothing to attach to; features are re-implemented here one
at a time. Endcord keeps running on the web client.

| Path | What |
|---|---|
| `crates/runtime` | The plugin engine: QuickJS, one context per plugin, time and memory limits, the `endcord` API, and `StandIn`, a fake client for tests |
| `crates/sigscan` | Finds code in a client build by the strings it uses and the calls it makes, never by fixed offsets. `cargo run --release --example anchors -- <exe> <text>...` reports what a locator would match |
| `crates/hook` | x86-64 inline hooks for Windows: the first instructions move to a trampoline, a jump to the detour takes their place |
| `crates/loader` | The `endcord.dll` loaded into Discord: finds its code, hooks the gateway, runs the engine |
| `crates/launcher` | Starts Discord with the loader. `endcord-launch` is the CLI |
| `crates/app` | Endcord's control panel: a native window (WebView2) over a localhost page to turn plugins on and off, edit their settings, and watch what the loader found, hooked and runs. `endcord` is the CLI |
| `crates/common` | The files the loader and the Endcord app share: config, status, the built-in plugins |
| `plugins/` | The 50 built-in plugins, as plain JS |
| `manifests/phoenix.json` | The locators the loader resolves in a build |
| `types/endcord.d.ts` | The plugin API |

## A plugin

```js
export default definePlugin({
    name: "Hide Typing",
    description: "Nobody shows as typing",
    authors: [{ name: "rootpoi" }],
    start(ctx) {
        ctx.gateway.intercept("TYPING_START", () => null);
    }
});
```

Plugins never see your token: events and requests reach them without headers, and `ctx.discord.request` is signed
outside JavaScript. The 50 built-ins only need gateway events and local storage today, because the HTTP hook is not
wired up yet.

## Build and run

Rust 1.85 or newer; on Windows, the MSVC build tools (QuickJS is C).

```
cargo test --workspace
```

To run it against your own Discord Phoenix on Windows — close Phoenix first, then:

```
cargo build --release -p endcord-launcher -p endcord-loader -p endcord-app
target\release\endcord-launch --restart --dll target\release\endcord.dll
```

`endcord-launch` prints what the loader found and hooked, and starts the control panel in the tray unless `--no-panel`
is given. `--plain` starts Phoenix without Endcord; `--panel-only` starts just the panel in the tray; `--dry-run` checks
a build in a Discord that never runs.

## The control panel

```
cargo run -p endcord-app
```

It opens its own window, with a tray icon and a global `Ctrl+Shift+E` that brings it forward from any app. Closing the
window hides it; **Quit** in the tray menu ends it. The page is served to `127.0.0.1` only, so it works whether or not
Discord is running and the loader picks changes up within a second. `--browser` opens the default browser instead of the
native window, `--no-open` serves without any UI, and `--hidden` starts in the tray. `--home <dir>` points it at another
Endcord folder and `--port <n>` picks the port.

The panel needs the WebView2 runtime (already installed with Edge on current Windows). `WebView2Loader.dll` is copied
next to `endcord.exe` at build time; if the window cannot start, the panel falls back to the browser instead of failing.
