# Endcord Native

Endcord for Discord's native desktop client (Rust + GPUI, codename Phoenix). Original code under
GPL-3.0-or-later: fork it, and keep your fork open.

**Status: in progress.** How it fits together is in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), and what the client
turned out to be and what happens next in [docs/ROADMAP.md](docs/ROADMAP.md).

Endcord Native is not a port of [Endcord](https://endcord.com). Phoenix is compiled Rust with no JavaScript engine
and no CSS, so plugins that rewrite Discord's scripts have nothing to attach to; features are re-implemented here one
at a time. Endcord keeps running on the web client.

| Path | What |
|---|---|
| `crates/runtime` | The plugin engine: QuickJS, one context per plugin, time and memory limits, the `endcord` API, and `StandIn`, a fake client for tests |
| `crates/sigscan` | Finds code in a client build by the strings it uses and the calls it makes, never by fixed offsets. `cargo run --release --example anchors -- <exe> <text>...` reports what a locator would match |
| `crates/hook` | x86-64 inline hooks for Windows: the first instructions move to a trampoline, a jump to the detour takes their place |
| `crates/loader` | The `endcord.dll` loaded into Discord: finds its code, gates on it, hooks the gateway, runs the engine |
| `crates/launcher` | Starts Discord with the loader. `endcord-launch` is the CLI |
| `crates/app` | Endcord's control panel: a local page to turn plugins on and off, edit their settings, and watch what the loader found, hooked and runs. `endcord` is the CLI |
| `crates/common` | The files the loader and the Endcord app share: config, status, the built-in plugins |
| `plugins/` | The built-in plugins, as plain JS |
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
outside JavaScript.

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

`endcord-launch` prints what the loader found and hooked. `--plain` starts Phoenix without Endcord; `--dry-run` checks
a build in a Discord that never runs.

To turn plugins on and off, edit their settings, and watch what the loader found, hooked and runs, open the control
panel — a local page served to this machine only:

```
cargo run -p endcord-app
```

It opens `http://127.0.0.1:8787` in your browser. `--home <dir>` points it at another Endcord folder, `--port <n>`
picks the port, `--no-open` leaves the browser alone.
