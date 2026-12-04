# Endcord Native architecture

Endcord for Discord's native client (Rust + GPUI, codename Phoenix). Original code, GPL-3.0-or-later. Endcord for the
Electron and web client lives in Endcord/Endcord; nothing here is shared with it or with other Phoenix projects.

## Crates

| Crate | Role | Needs the client |
|---|---|---|
| `runtime` | QuickJS plugin engine and the `endcord` API. Talks to the client only through the `Host` trait | no |
| `sigscan` | Finds code in a client build by strings, call shape and panic paths, never by fixed offsets. One-pass `XrefIndex`, locators as a JSON manifest, a `report` tool that gates a build | no |
| `hook` | x86-64 inline hooks for Windows: moves a function's first whole instructions to a trampoline (relative branches and RIP-relative operands fixed up) and writes a jump to the detour. The planner is pure and tested anywhere; installing needs Windows | no |
| `common` | What the loader inside Discord and the Endcord app share through files: paths, the config, the status report, the built-in plugins. The two sides never talk directly | no |
| `loader` | The `endcord.dll` loaded into Discord. Finds the manifest's main functions in the live image, refuses the build if any is missing, hooks the gateway, and runs `EngineThread` with a Phoenix `Host` | yes |
| `launcher` | Starts Discord suspended, injects the loader, runs `endcord_init` before Discord's main thread, then resumes. Ships the `endcord-launch` CLI | barely |
| `app` | Endcord's control panel: a native WebView2 window over a std-only localhost server, with a tray icon and a global `Ctrl+Shift+E`, to turn plugins on and off, edit settings, apply packs and profiles, and read the loader's status and log. Only reads and writes the `common` file contract. Ships the `endcord` CLI | no |

`runtime` ships with `StandIn`, a fake client: plugins, the API and the tests run without Discord. The built-in plugins
(`plugins/*.js`) are tested against it with the payloads Discord sends.

## The panel window

`crates/app` serves the page from a loopback-only server and shows it in its own WebView2 control inside a plain Win32
frame (`window.rs`). The native window is not a second implementation of the UI: the HTML/CSS/JS in `crates/app/ui` is
the same page `--browser` opens, and the API behind it is the same file contract. A tray icon keeps it one click away,
`Ctrl+Shift+E` toggles it from any app, and closing the window hides it rather than quitting. If WebView2 cannot start,
the panel falls back to the default browser instead of failing. A second `endcord` start posts a message to the open
window instead of starting a second server.

The launcher starts the panel with `--hidden` after Discord is up, so the tray icon and the shortcut exist without a
window appearing on every launch. `WebView2Loader.dll` is Microsoft's redistributable loader, vendored under
`crates/app/vendor` and copied next to the executable by `crates/app/build.rs`.

## The file contract

The loader (inside Discord) and the Endcord app never call each other. They share `%APPDATA%\EndcordNative`: the app
writes `config.json` (which plugins are on) and `settings/<id>.json`; the loader watches those, applies changes live,
and writes `status.json` (what it found, hooked and runs) and `logs/endcord.log`. Either side can restart, update or be
missing without breaking the other. `ENDCORD_HOME` overrides the folder, which is how the tests give each run its own.

The same contract carries the newer pieces: `themes/<id>.json` and `theme` in the config (the active colour theme),
`updates/` (the last update check, and a staged update the launcher installs before it next starts Discord), and
`panel-request.json` (the page Discord's sidebar asked the panel to show; the loader writes it and starts
`endcord.exe --page`, and the page follows a fresh request once).

## Discord's settings sidebar

`crates/loader/src/settings_map.rs` finds the sidebar's moving parts by the shape of the code: three functions come from
`manifests/phoenix-settings.json` (sidebar host, label lookup, section view), and the rest is derived from them — the
group table and its loop bound, the icon-flag table, the per-id filter (the one small function that tail-jumps to the
key lookup), the load path and the offset of the selected-section byte (from the small page-switch functions that store
it and call the load path). Every step is checked, and the result is cached per build. `settings.rs` then adds a group
to a copy of the table, hooks the filter, label lookup, section view and load path, and on a click on an Endcord row
puts the previous section back before Discord's load path runs, so no Discord code sees an id it doesn't know.

## Rules

- **Plugins never see the token.** Requests reach plugins as `{ method, path, query, body }` without headers.
  `ctx.discord.request` is signed by the host, outside JavaScript.
- **One context per plugin.** Each plugin gets its own JS global scope, so a plugin can't read, change or break another.
  The engine's entry points (`__endcord`) can't be overwritten from plugin code.
- **Time budget per call** (default 50 ms). A plugin over budget is interrupted (uncatchable) and the event passes on
  unchanged. Memory is capped for the whole runtime (default 64 MB).
- **Errors stay with their plugin.** A hook that throws is logged under the plugin's id; the rest keep running.
- **Stop means gone.** Everything a plugin registers through its `ctx` is removed when it stops.
- **JSON at the boundary.** Gateway payloads, requests, settings and storage cross Rust↔JS as JSON text.
- **Client binaries only from Discord's own servers.** No reuploads, no offsets in the repo: `sigscan` locators run
  against each build, and CI runs them on every new one.
- **A locator finds exactly one function or it fails.** Locators are data (a JSON manifest), not code. Several matches
  is a failure, not a guess, and the loader refuses a build where any main locator fails rather than hooking the wrong
  code.

## Event flow

Gateway event `T` with payload `P`:
1. Every running plugin with `gateway.intercept(T)` gets `P` in load order. `undefined` keeps it, an object replaces
   it for the next plugin, `null` drops the event (nothing after sees it), and `ctx.gateway.retype(U, Q)` sends it on
   as event `U` with payload `Q` (ending the intercepts, like a drop).
2. Every plugin with `gateway.on(T)` — or `on(U)` after a retype — sees the final payload.

The engine only calls plugins that registered for `T`. Which events any plugin wants lives in a `Wants` set the loader
reads from the hook without touching the engine, so a frame nobody wants passes through on one lock-free lookup — an
idle Endcord costs almost nothing per frame.

**On the wire.** The loader can't invent a frame, so a dropped event is rewritten to an unknown event name
(`ENDCORD_DROPPED`) that the client skips, and a retype rewrites the frame's `t` and `d` in place. The sequence number
is kept either way, so resuming the session still works. A replaced or retyped frame goes back to Discord as Endcord's
own bytes, borrowed for the one call: Discord's buffers and allocator are never touched.

HTTP requests go through `http.onRequest` the same way (`false` or `null` blocks the request); answers go through
`http.onResponse`. Paths are without the `/api/vN` prefix: `/channels/123/messages`. (The HTTP hook is not wired up
yet; see the roadmap.)

## Threading

`Engine` is single-threaded (QuickJS is). `EngineThread` owns one on a dedicated thread; client threads send calls and
wait with a timeout. A call that doesn't answer in time counts as "unchanged", so a plugin can never hang the client.
The `Wants` set is the one piece shared across threads without the engine: it is read on every frame, updated only when
a plugin subscribes, stops or unloads.

## Getting in, and getting out of the way

The launcher starts Discord suspended and runs `endcord_init` in a remote thread while Discord's main thread has not run
an instruction, so the gateway hook is in place before the first frame. Nothing in the loader may take Discord down:
`endcord_init` and the frame detour are each wrapped so any failure ends in "run the original, unchanged", and the
watcher thread catches its own panics. The gate is the rule that makes this safe — if any locator in the manifest fails
to resolve to exactly one function, the loader hooks nothing, writes why to `status.json`, and Discord runs as if
Endcord were not there. A build we do not recognise gets a plain Discord, never a half-hooked one.

## Phases

1. **Done:** runtime, API, sigscan with call-shape locators, the stand-in host, and tests. No client needed.
2. **Done:** `hook`, `loader`, `launcher`, the gate, the file contract, and the gateway hook.
   Dropping, replacing and retyping events; 50 built-in plugins. Verified against the real Phoenix build.
3. **Done:** the Endcord panel — its own WebView2 window, tray icon, `Ctrl+Shift+E`, plugin settings, packs, profiles,
   notifications and log — plus a "start Discord with Endcord" button and launcher auto-start.
4. **Next:** the HTTP hook (`ctx.discord.request` and request/response rewriting), which brings back the outgoing half
   (silent typing, no track, no reply mention) as real plugins.
5. **Later:** installer integration, and more of the Endcord plugins worth re-implementing.
