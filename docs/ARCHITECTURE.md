# Endcord Phoenix architecture

Endcord for Discord's native client (Rust + GPUI, codename Phoenix). Original code, GPL-3.0-or-later. Endcord for the
Electron and web client lives in Endcord/Endcord; nothing here is shared with it or with other Phoenix projects.

## Crates

| Crate | Role | Needs the client |
|---|---|---|
| `runtime` | QuickJS plugin engine and the `endcord` API. Talks to the client only through the `Host` trait | no |
| `sigscan` | Finds code in a client build by strings, call shape and panic paths, never by fixed offsets. One-pass `XrefIndex`, locators as a JSON manifest, a `report` tool that gates a build | no |
| `hook` | x86-64 inline hooks for Windows: moves a function's first whole instructions to a trampoline (relative branches and RIP-relative operands fixed up) and writes a jump to the detour. The planner is pure and tested anywhere; installing needs Windows | no |
| `common` | What the loader and the launcher share through files: paths, the config, the status report, the built-in plugins, updates, and what Endcord's pages in Discord show (`page`) | no |
| `loader` | The `endcord.dll` loaded into Discord. Finds the manifest's main functions in the live image, refuses the build if any is missing, hooks the gateway, runs `EngineThread` with a Phoenix `Host`, and draws Endcord's settings pages inside Discord's own settings | yes |
| `launcher` | Installs a newer release if there is one, then starts Discord suspended, injects the loader, runs `endcord_init` before Discord's main thread, and resumes. Ships the `endcord-launch` CLI | barely |

`runtime` ships with `StandIn`, a fake client: plugins, the API and the tests run without Discord. The built-in plugins
(`plugins/*.js`) are tested against it with the payloads Discord sends.

## Settings live in Discord

Endcord has no window of its own. Its settings are three tabs (Endcord, Plugins, Updater) as pages in Discord's own
User Settings, drawn by the loader with Discord's own cards, switches and buttons; [SETTINGS-PAGE.md](SETTINGS-PAGE.md)
has how. What the pages show is plain data built in `common::page`, so it is
tested without Discord.

## The file contract

Everything a page changes is a file under `%APPDATA%\EndcordPhoenix`: `config.json` (which plugins are on, update
options) and `settings/<id>.json` (each plugin's options). The loader watches those and applies changes live,
and writes `status.json` (what it found, hooked and runs) and `logs/endcord.log`. A file edited by hand works the same
as a switch flipped in Discord. `ENDCORD_HOME` overrides the folder, which is how the tests give each run its own.

The same contract carries `updates/` (the last update check, and a staged update `endcord-launch` puts in place before
it starts Discord).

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
`http.onResponse`. Paths are without the `/api/vN` prefix: `/channels/123/messages`. A general HTTP hook is not wired
up yet (see the roadmap); what is, each found by its shape and cached per build:

- `POST /channels/:id/typing`, asked about from the function Phoenix's `typing` command calls (`typing.rs`).
- `POST /channels/:id/messages`, the content: the create-message body's `Serialize` impl, lent the plugins' text for
  the call; text commands ("/name words") are answered first (`serde_hooks.rs`). A route with `{ slow: true }` makes
  the client wait up to 3 s instead of 250 ms, for a handler that fetches something with `net.fetchSync`.
- `@send:VOICE_STATE_UPDATE` (`self_mute`) and `@send:ATTACHMENT` (`filename`) through `gateway.onSend`, from the
  `Serialize` impls of the voice state update and of a message attachment.
- `GET /users/:id/profile`, the answer, from the function that parses a profile's body; users' overrides
  (`ui.overrideUser`, `overrides.rs`) go in first, as on the gateway.
- Pictures: `ui.image(url)` gives a stand-in hash (hex, `ecec…`, as long as the address); Phoenix builds its avatar,
  banner or badge address around it, and the media loader's entry (`media/src\loader.rs`) gets the picture's address
  written over it in the same buffer (`images.rs`). Nothing is allocated on Discord's heap.

**Endcord's own events.** Besides Discord's, plugins can listen to `ENDCORD_USER_ACTION`: the loader puts a small stub
in front of the Phoenix functions that act for you on relationships, group DMs and leaving a server
(`crates/loader/src/actions.rs`), which notes the action and goes on into the function unchanged. A plugin started
after READY gets READY again (only its own listeners), so it begins with what Discord has, as Endcord's plugins read
Discord's stores when they start.

**Timers, notifications and pets.** `setTimeout`/`setInterval` run on the engine thread when due (cleared when the
plugin stops); `ctx.ui.toast` is a Windows notification (`notify.rs`); `ctx.ui.pet` draws a pet in a see-through window
of its own over Discord's (`pets.rs`).

## Threading

`Engine` is single-threaded (QuickJS is). `EngineThread` owns one on a dedicated thread; client threads send calls and
wait with a timeout, or post a call and don't wait (Endcord's own events), and the thread runs due timers between
calls. A call that doesn't answer in time counts as "unchanged", so a plugin can never hang the client.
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
   Dropping, replacing and retyping events; 8 built-in plugins (50 until 2026-12-08). Verified against the real Phoenix build.
3. **Done, then retired:** a separate control-panel window (WebView2). Its job moved into Discord's own settings
   (phase 5), and the window was removed.
4. **Next:** the HTTP hook (`ctx.discord.request` and request/response rewriting), which brings back the outgoing half
   (no track, no reply mention) as real plugins. Typing is already routed: Silent Typing blocks it.
5. **Later:** installer integration, and more of the Endcord plugins worth re-implementing.
