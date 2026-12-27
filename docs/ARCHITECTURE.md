# Architecture

Endcord Phoenix is Endcord for Discord's native client (Rust and GPUI, codename Phoenix). It is original code under
GPL-3.0-or-later. Endcord for the Electron and web client lives in Endcord/Endcord, and nothing here is shared with it
or with other Phoenix projects.

## Crates

| Crate | Role | Needs the client |
|---|---|---|
| `runtime` | QuickJS plugin engine, a runtime per plugin with its own limits and permissions, and the `endcord` API. Talks to the client only through the `Host` trait | no |
| `sigscan` | Finds code in a client build (PE or ELF, x86-64 in release) by strings, call shape and panic paths, never by fixed offsets. A one-pass `XrefIndex`, locators as a JSON manifest, and a `report` tool that checks a build | no |
| `hook` | Inline and call-site hooks for x86-64 on Windows and Linux. Moves a function's first whole instructions to a trampoline, with relative branches and PC-relative operands fixed up, and writes a jump to the detour. A call-site hook routes one direct or rip-relative call through a near stub without changing its arguments or return address. The planners are pure and tested anywhere | no |
| `common` | What the loader and the launcher share through files: paths, the config, the status report, the built-in plugins, updates, and the content of Endcord's pages (`page`) | no |
| `loader` | `endcord.dll` or `libendcord.so`, loaded into Discord. Finds the manifest's main functions in the live image, hooks what it finds (and stays out only if nothing can be hooked), runs `EngineThread` with a Phoenix `Host`, and draws Endcord's settings pages inside Discord's own settings | yes |
| `launcher` | Installs a newer release if there is one, installs the app (desktop entry on Linux, Start menu shortcut and Apps & Features entry on Windows), starts Discord with the loader (suspended injection on Windows, `LD_PRELOAD` on Linux), and ships the `endcord-launch` CLI | barely |

`runtime` ships `StandIn`, a fake client, so plugins, the API and the tests run without Discord. The built-in plugins
(`plugins/*.js`) are tested against it with the payloads Discord sends.

## Settings

Endcord has no window of its own. Its settings are pages in Discord's User Settings (Endcord, Plugins, Updater, and
Custom Profile while CustomProfile is on), drawn by the loader with Discord's own cards, switches and buttons.
[SETTINGS-PAGE.md](SETTINGS-PAGE.md) has the details. What the pages show is plain data built in `common::page`, so it
is tested without Discord.

### Files

Everything lives under `%APPDATA%\EndcordPhoenix` on Windows or `$XDG_DATA_HOME/EndcordPhoenix` (or `~/.local/share/EndcordPhoenix`) on Linux:

| Path | What |
|---|---|
| `config.json` | Which plugins are on, update options, Endcord's own options |
| `plugins/` | Your own plugins, as `.js` files |
| `settings/<id>.json` | Each plugin's options |
| `storage/` | Data plugins keep, at most 16 MB each |
| `snapshots/` | Plugin enabled/disabled states only: one a day, and one before a profile switch, a pack or a restore. Secret settings, plugin links and storage are not snapshotted |
| `status.json` | What the loader found, hooked and runs |
| `starting.json`, `last-good.json` | Starts that ended early, and the plugins of the last one that stayed up |
| `crash.json` | A fault inside one of Endcord's hooks, written as it happens and read at the next start |
| `guard.json` | Crashes per Discord build. A hook that crashed stays off on that build until the Endcord page or `endcord-launch --reset-guard` turns it back on |
| `logs/endcord.log` | The log |
| `updates/` | The last check (`check.json`), a staged update that `endcord-launch` puts in place before it starts Discord, the version it replaced (`previous/`), and what the update installed and whether it still matches (`installed.json`, `integrity.json`) |
| `cache/` | Per-build maps of Discord's code, and oneko's sprite sheet |

The loader watches `config.json` and `settings/` and applies changes live, so a file edited by hand works the same as a
switch flipped in Discord. `ENDCORD_HOME` overrides the folder, which is how the tests give each run its own.

### The sidebar

`crates/loader/src/settings_map.rs` finds the sidebar's moving parts by the shape of the code. Three functions come
from `manifests/phoenix-settings.json`: the sidebar host, the label lookup and the section view. The rest is derived
from them:

- the group table and its loop bound
- the icon-flag table
- the per-id filter, the one small function that tail-jumps to the key lookup
- the load path and the offset of the selected-section byte, from the small page-switch functions that store it and
  call the load path

Every step is checked, and the result is cached per build. `settings.rs` then adds a group to a copy of the table and
hooks the filter, the label lookup, the section view and the load path. Discord's code never sees an Endcord id: a click
on an Endcord row selects section 0 with Endcord's page over it, or, when the page can't be drawn, puts the previous
section back before Discord's load path runs.

## Rules

- Requests reach plugins as `{ method, path, query, body }` without authorization headers. Structured events and responses
  are filtered for sensitive fields, and `ctx.discord.me()` is a public display-field projection. Message text may still
  carry personal information. The host's `ctx.discord.request` only accepts the built-in Custom Profile's approved
  profiles-channel operations after explicit consent, and adds session authorization outside JavaScript.
- One QuickJS runtime per plugin, made when it starts and freed when it stops. Each plugin has its own global scope,
  memory limit (64 MB by default), interrupt deadline and promise job queue, so it can't read, change, starve or break
  another. The engine's entry points (`__endcord`) can't be overwritten from plugin code.
- Each call has a time budget, 50 ms by default and a second for `start()`. A plugin over budget is interrupted (it can't catch that) and the event
  passes on unchanged. Promise jobs a call leaves waiting run in later turns of the engine thread, at most 10 ms per
  plugin per turn. A plugin whose jobs fill every turn for ten seconds is stopped and says so in a toast.
- A plugin's storage and settings files hold at most 16 MB each, and it has at most 6 of the 16 web requests that can
  be in flight at once. Plugin-provided log text is omitted, while plugin IDs and error counts support diagnostics.
- Permissions. API version 2 plugins declare capabilities beyond settings, storage, log and timers:
  `gateway-read`, `gateway-write`, `ui-actions`, `state`, `requests`, `discord-api`, `net`, `users`, `clipboard` and `open`.
  Version 1 retains its combined gateway and implicit UI grants
  ([PLUGINS.md](PLUGINS.md#permissions) lists what each covers). The bridge refuses the rest in Rust, so patching
  JavaScript's built-ins doesn't get past it, and holds a plugin to what it declared when it loaded, which is what its
  settings show.
- Errors stay with their plugin. A hook that throws is logged under the plugin's id, and the rest keep running.
- Stopping a plugin removes everything it registered through its `ctx`.
- Gateway payloads, requests, settings and storage cross between Rust and JS as JSON text. Plugin-facing payloads are sanitized separately from the native Discord data; private native fields are not rewritten. `state` reads compact metadata, including guild member and role records, projected from supported gateway events before plugin interception; bounded tables live in memory and reset on READY.
- Third-party `networkHosts` are reviewed with permissions and exact source hash. The transport checks the active grant before resolution, transmission and response delivery.
- Endcord's own updates come as separate files checked against the release's `SHA256SUMS` and for being whole x86-64
  binaries of the right kind, over WinHTTP on Windows and curl elsewhere. `SHA256SUMS` itself must carry a signature made
  off GitHub under the release keys built into `crates/common/src/update.rs` ([RELEASING.md](RELEASING.md)). Nothing
  downloaded is ever run as a program.
- Client binaries come only from Discord's own servers. There are no reuploads and no offsets in the repo: `sigscan`
  locators run against each build, so CI can check every new one.
- A locator finds exactly one function or it fails. Locators are data in a JSON manifest, not code. Several matches is a
  failure, not a guess: a locator that fails is left unhooked rather than hooking the wrong code.

## Event flow

For gateway event `T` with payload `P`:

1. Each running plugin with `gateway.intercept(T)` gets `P`, in load order. `undefined` keeps it, an object replaces it
   for the next plugin, and `null` drops the event so nothing after sees it. `ctx.gateway.retype(U, Q)` sends it on as
   event `U` with payload `Q` and, like a drop, ends the intercepts.
2. Each plugin with `gateway.on(T)`, or `on(U)` after a retype, sees the final payload.

The engine only calls plugins that registered for `T`. The events any plugin wants are kept in a `Wants` set the loader
reads from the hook without touching the engine. A frame nobody wants passes through on one lock-free lookup, so an
idle Endcord costs almost nothing per frame.

The loader can't invent a frame. A dropped event is renamed to `ENDCORD_DROPPED`, which the client skips, and a retype
rewrites the frame's `t` and `d` in place. The sequence number is kept either way, so resuming the session still works.
A replaced or retyped frame goes back to Discord as Endcord's own bytes, lent for that one call. Discord's buffers and
allocator are never touched.

### Requests

Requests go through `http.onRequest` the same way (`false` or `null` blocks a new message, while an edit is left
unchanged), and answers through `http.onResponse`. Paths have no `/api/vN` prefix: `/channels/123/messages`.
`ctx.discord.request` is separate from these hooks: the host only sends the approved profiles-channel operations through
its own HTTPS client. These sites are hooked, each found by its shape and cached per build:

- `POST /channels/:id/typing`, asked from the function Phoenix's `typing` command calls (`typing.rs`).
- `POST /channels/:id/messages`, the content and sticker IDs. The create-message body's `Serialize` impl is lent the
  plugins' text and sticker IDs for the call, and text commands ("/name words") are answered first (`serde_hooks.rs`).
  A route registered with `{ slow: true }` makes the client wait up to 3 s instead of 250 ms, for a handler that
  fetches something with `net.fetchSync`.
- `PATCH /channels/:id/messages/:id`, the edited content and the channel/message IDs. The call that turns the update
  body's `content` into a JSON string is routed through a near call stub after the whole update-message builder's hash is
  checked and its channel/message fields are read (`serde_hooks.rs`). The replacement string is copied by the original
  call, so Discord's own string is never modified. Unknown builds leave this hook off.
- `@send:VOICE_STATE_UPDATE` (`self_mute`) and `@send:ATTACHMENT` (`filename`) through `gateway.onSend`, from the
  `Serialize` impls of the voice state update and of a message attachment.
- `GET /users/:id/profile`, the answer, from the function that parses a profile's body. Users' overrides
  (`ui.overrideUser`, `overrides.rs`) go in first, as on the gateway.
- The Member Since date, from the small date helper Phoenix formats it with. Found from its call site, the one place
  that turns a user id into its creation time for the profile (`member_since.rs`).
- The message context menu on Windows and Linux. `ui.messageMenu(label, handler)` adds a row to the native menu on
  builds where the measured menu builder is found; clicking it calls the plugin handler with the message and channel
  IDs. Elsewhere the registration is a no-op.
- Pictures. `ui.image(url)` returns a stand-in hash (hex starting `ecec`, as long as the address). Phoenix builds its
  avatar, banner or badge address around it, and the media loader's entry (`media/src\loader.rs`) gets the picture's
  address written over it in the same buffer (`images.rs`). Nothing is allocated on Discord's heap.

### Endcord's own events

Plugins can also listen to `ENDCORD_USER_ACTION`. The loader puts a small stub in front of the Phoenix functions that act
for you on relationships, group DMs and leaving a server (`crates/loader/src/actions.rs`). The stub notes the action and
goes on into the function unchanged.

A plugin started after READY gets READY again, on its own listeners only, so it begins with what Discord has, the way
Endcord's plugins read Discord's stores when they start.

### Timers, notifications and pets

`setTimeout` and `setInterval` run on the engine thread when due and are cleared when the plugin stops. `ctx.ui.toast`
is a desktop notification (`notify.rs` on Windows, `notify-send` on Linux). `ctx.ui.pet` draws a pet in a see-through
window of its own over Discord's (`pets.rs`).

## Threading

One engine thread runs plugin jobs, timers and promise callbacks. The queue holds at most 256 jobs.
Submissions never wait for capacity. A rejected synchronous hook passes the event through, and rejected
asynchronous notifications are counted and logged. A call whose deadline expires before it starts is
skipped. A callback already executing remains subject to its own plugin budget.

The `Wants` set tracks active subscriptions. On Windows and Linux, Message Logger publishes a bounded per-channel
menu index as it observes edits and deletions. The UI reads it without a round trip to QuickJS. Stopping
the plugin clears the index and tint marks. Local updates carry a delivery ticket. The engine receives
confirmation only after the native frame handler returns. A missing, expired or stale ticket leaves the
history intact. This confirms delivery to the handler. The UI test independently checks the rendered row.

## Startup and failure

The launcher starts Discord suspended on Windows and runs `endcord_init` in a remote thread before Discord's main
thread has run an instruction, so the gateway hook is in place before the first frame. On Linux the loader is
preloaded and its constructor installs the hooks before `main`, with the same rule.

Nothing in the loader may take Discord down. `endcord_init` and the frame detour are each wrapped so any failure ends in
running the original unchanged, and the watcher thread catches its own panics. A locator in the manifest that doesn't
resolve to exactly one function is left unhooked and named in `status.json` and on the Endcord page, and everything that
doesn't need it still runs: a build that moved the gateway handler loses gateway events, not the settings pages or the
message hooks. Only when nothing at all can be hooked (not a Discord build Endcord knows, or not Discord) does the
loader stay out entirely, and Discord runs as if Endcord weren't there.

### Surviving Discord updates

Nothing is found by a fixed address. The gateway hook comes from the manifest's locators, the sidebar from
`settings_map`, the message, voice, profile and picture hooks from `serde_hooks`, and typing and Member Since from their
own call sites. Each result is cached per build with its first bytes and checked again on the next start.

The settings pages call Discord's UI functions directly, with struct sizes and field offsets measured by hand, so they
are held to a stricter rule (`native_map.rs`, `shape.rs`). Each function is compared with what was measured, its whole
body with the linker's addresses masked out. Any change to an instruction, a constant or a field offset is a different
function, and the page stays off rather than call it. A function is found on a new build from a unique prefix of its own
code, or, for small functions Discord compiles many copies of, from a unique call to it. The layouts the page writes into
without calling anything are pinned the same way: `StyleRefinement`'s Debug impl reads every style field, and Discord's
own floating layers set the hitbox flag right after `interactivity_of`. Icon numbers come from Discord's table of icon
names. `cargo run --release -p endcord-loader --example native_shapes` measures all of it again.

### Crash guard

Each detour runs in a scope naming its feature (`guard.rs`). A vectored exception handler notes an access violation, illegal
or privileged instruction, or integer division by zero inside a scope, in a hook's trampoline, or anywhere in `endcord.dll`, to `crash.json` without allocating, and lets the crash
go on. The next start counts it in `guard.json` and leaves that feature off on that Discord build, until the Endcord
page's Turn back on, `endcord-launch --reset-guard`, or a newer Endcord. Calls into Discord's original functions with
plain data (JSON, text, numbers) run outside the scope, so a crash of Discord's own doesn't turn a feature off.

### Starts that end early

The crash guard only sees faults it can pin on a feature. `common/src/boot.rs` catches the rest: an abort, a hang that
gets killed, a crash somewhere else. The loader writes `starting.json` at init and removes it after 30 seconds up, at a
normal exit (`DllMain` on Windows, `atexit` on Linux), or when the launcher closes Discord itself. If
it's still there at the next start, that start ended early. After three in a row, one start runs with every plugin
that's on kept off, and the Endcord page names the plugins turned on since Discord last stayed up
(`last-good.json`). A plugin turned on during that start runs as usual. The next start is normal again.

When no start has stayed up since an update and even the start with plugins held back ended early, the release is at
fault, not a plugin. The launcher puts the previous version back before the next start, skips the broken one, turns
automatic updates off and says why on the Updater page. Electron Endcord does the same (its ADR 0003).

What's done and what comes next is in [ROADMAP.md](ROADMAP.md).
