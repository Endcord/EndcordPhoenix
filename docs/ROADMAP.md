# Roadmap

Written 2026-11-27, updated 2026-12-05, against Discord Phoenix 0.1.0.2208 on Windows x86-64.

**Endcord Native is not a port of Endcord.** That decision is forced by the client, not chosen: Phoenix has no
JavaScript engine and no CSS, so of Endcord's 482 plugins, 267 (55%) that rewrite Discord's JavaScript and 173 (36%)
more that look its internals up through webpack have nothing to attach to. 26 (5%) need only behaviour — gateway
events, request rewriting, commands — and run on the engine as it already stands. Those 26 are the first release.
Everything else is re-implemented natively, feature by feature, or stays in [Endcord](https://endcord.com) on the web
client, which keeps working for as long as that client is JavaScript.

## What the client is

Measured by reading the installed build; nothing was run.

| | |
|---|---|
| Shape | One `Discord.exe`, 494 MiB, 45 files in the install. No modules directory, so an update replaces everything |
| Code | 307 MiB in `.text`, 2,027,231 functions in the exception table, 181 MiB read-only data |
| UI | GPUI (Discord's own `gpui-pre` 0.3.11) drawing through wgpu 30. Styles are Rust, not CSS |
| Source | Rust monorepo `libdiscord`: `crates/client` (gateway, http, state — **shared with mobile**), `discord-desktop` (nav, chat, ui, voice, kit), `discord-desktop-platform`, `ops-*` per feature |
| Scripting | None. No v8, QuickJS, JavaScriptCore, boa, deno_core, wasmtime or CEF |
| WebView2 | Present, but only for Activities, the Turnstile captcha and age verification — never Discord's own UI |
| Other surfaces | `accesskit` 0.25 exposes a semantic tree of the UI; `rpc_ipc.rs` serves a local RPC port (the install's `app.port` holds port and token) |

## What we can already find in it

`cargo run --release --example anchors -- <Discord.exe> <text>...` reports what a locator would match, reading only.
Against the real build:

- **The gateway event table.** Two functions load both `MESSAGE_CREATE` and `TYPING_START`; nothing else loads both.
  That intersection is the dispatch anchor.
- **Any source file's functions.** Every `panic!` stores its file path as a pointer and length in data, and the code
  loads the pair, not the text. `str_table` collects all 405,415 of them in 23 ms, and `functions_in_file` then walks
  back to the code: `client/src\ops\typing.rs` to 5 functions, `gateway/src\transport.rs` to 12,
  `client/src\command.rs` to 4. This is the strongest locator we have, because the paths come from Discord's own
  source layout rather than from anything we guessed.

Both were wrong before they were measured: a plain reference search found none of the panic paths, because the
reference points at the fat pointer in data rather than at the text. Assume every locator is wrong until it runs
against a real build.

The phases below are the plan.

## Phase 1: locate reliably, and fast — done

The one-pass index was the gap. `references_to` rescanned all 307 MiB of code per target, so one anchor cost 3 to 55
seconds — fine for the tool, hopeless in a loader at startup.

- **Done.** `XrefIndex` (`crates/sigscan/src/xref.rs`): one pass over code collects every RIP-relative reference and
  `E8` call into two tables sorted by target, so a lookup is a binary search. Its decode matches the linear
  `references_to`/`calls_to` byte for byte, checked against this crate's own binary in the file and mapped layouts
  (`tests/xref_index.rs`). On a 0.3 MiB binary the index builds in ~0.3 ms and all locators resolve in tens of µs; the
  494 MiB real build still has to be measured on a legitimately obtained copy.
- **Done.** Locators as data: a JSON manifest (`crates/sigscan/src/locator.rs`), each locator an intersection of
  constraints (`uses_str`, `uses_string`, `in_file`, `via_stub`). `via_stub` follows a call shape — the function a named
  caller reaches as the second of two consecutive calls, where the first callee is a small stub whose own first call is
  the result — which is how Phoenix's blocked page and its access read are told apart from everything else. A locator
  that does not resolve to **exactly one** function fails — `Many`, `None` and `Empty` are all failures, never a guess.
  Guessed leaf bounds are carried on `Function.guessed` so the report can flag them; absurd spans are still filtered by
  `functions_in_file` requiring the length immediate.
- **Done.** `report` tool (`crates/sigscan/examples/report.rs`): runs a manifest over a whole build, prints each main
  locator's single function or why it failed, and exits non-zero if any failed, so CI can gate a new Phoenix version.

## Phase 2: get in — done

- **Done.** `hook` (`crates/hook`): x86-64 inline hooks. `plan` takes the first whole instructions a 14-byte jump
  covers, refusing a function that returns too soon or branches into the patch; `relocate` re-encodes them for a
  trampoline (relative branches and RIP-relative operands fixed up) with `iced-x86`; the Windows half allocates the
  trampoline within rel32 reach and writes the jump. Tested by hooking hand-assembled functions in this process and
  running them (`tests/install.rs`).
- **Done.** `launcher` (`crates/launcher`): starts Discord suspended, writes the DLL path into it, runs a remote
  `LoadLibraryW`, then `endcord_init` — all before Discord's main thread — then resumes. `--dry-run` loads and
  initialises in a Discord that is ended instead of resumed, so a build can be checked without running the client.
  Tested end to end against a stand-in exe with the real loader (`tests/launch.rs`): it gets in, is refused as a
  stranger, and the program still runs.
- **Done.** `loader` (`crates/loader`, builds `endcord.dll`): reads Discord's image in memory, resolves the manifest
  (cached per build under its PE fingerprint, the cache ignored unless the bytes still match), runs `EngineThread` with
  a Phoenix `Host`, hooks the gateway, and keeps `status.json` current as plugins and settings change on disk.
- **Done — the gate:** if any main locator fails to resolve to exactly one function, the loader hooks nothing, says why
  in `status.json`, and Discord runs plain. A client that starts without Endcord beats one that crashes with it.

## Phase 3: the HTTP hook

The gateway hook installs and is now instrumented: the first frame it sees logs the detour's arguments (addresses and
lengths only), so one clean run confirms whether it is on the live frame path — see `docs/HOOKING-NOTES.md`. The frame
counter has stayed at zero on the live session so far, which points at the pre-existing live-path question rather than
at the gate.

The request-path **API** is in: `http.onRequest` / `onResponse` and `ctx.discord.request` (`crates/runtime`), with the
behaviour plugins written and tested against `StandIn`. What is left is the **live half**: locating Discord's request
builder (candidates noted in `docs/HOOKING-NOTES.md`), confirming its calling convention with a first-call argument
dump, then the loader's detour and `PhoenixHost::api`, so the host can sign a call as the user without the token ever
reaching JavaScript. That path belongs in `crates/http`, shared with mobile and far from the UI, so it is among the least
likely to move. Until then the 50 built-ins only use gateway events and local storage; the outgoing plugins (Silent
Typing, No Track, No Reply Mention) are not shipped rather than shipped broken.

## Phase 4: settings in our own window — done

`crates/app` (the `endcord` CLI) is Endcord's control panel. The page is served to 127.0.0.1 only and shown in its own
WebView2 window, with a tray icon, a global `Ctrl+Shift+E`, a browser fallback, and launcher auto-start in the tray
(`endcord-launch --panel-only` starts just the panel). Per
plugin there is a switch and a schema-driven settings form; per install there are packs, profiles, notifications, a
live log, theme choice and a "start Discord with Endcord" button. It writes `config.json` and `settings/<id>.json` and
reads `status.json` back, so it works whether or not Discord is running and the loader picks changes up within a second.
It reads each plugin's settings schema through the real engine, so the forms never drift from what the plugin accepts.
No GPUI hooks, so a Phoenix update cannot break it, and it wears Endcord's own colours.

The 50 built-ins are in [PLUGINS.md](PLUGINS.md). They were chosen from the plugins Endcord users actually turn on (the
"popular" 14 are also the panel's Popular pack) plus the common loggers, filters, privacy and data plugins that can be
built honestly on the gateway and local storage today.

## Phase 5: in-client UI, kept small — in progress

Written 2026-12-05 from reading the build; Phoenix isn't public, so the live checks wait for it
([SETTINGS-PAGE.md](SETTINGS-PAGE.md) has the checklist).

- **Done (sidebar):** an "Endcord Settings" group in Discord's User Settings with Endcord, Plugins, Themes and
  Updater, located by the shape of the code so new builds are mapped again rather than refused. A click opens the
  control panel on that page.
- **Done (themes):** Discord's own theme file is repainted before Discord reads it, so a theme applies to the whole
  client natively. Six built-in themes, user themes as JSON, chosen in the panel.
- **Experimental (pages in Discord):** the pages drawn with Discord's own switch rows, behind `ENDCORD_NATIVE_PAGE=1`
  and only on the measured build until its builders can be re-found by shape.
- **Done (updates):** the panel checks GitHub releases and stages an update; the launcher installs it before starting
  Discord; a tag publishes the release.

Reading the UI can go through AccessKit's tree; drawing in it hooks GPUI's element tree, which is the most
version-fragile thing in this document. Pick a handful of features worth that cost rather than chasing the plugin list.

## Not doing

- Porting the 267 patch plugins or the 173 webpack plugins. There is no JavaScript to patch and no module graph to
  search. Re-implement the features that earn it.
- A CSS or theme engine. GPUI styles in Rust; a stylesheet has nothing to apply to.

## Rules

- Clean-room: no code from Sunbird or any other Phoenix project. Ideas from their documentation only.
- Phoenix binaries come from Discord's own servers, or from a copy whose Authenticode signature is valid, is Discord
  Inc.'s, and has nothing appended after the certificate table.
- Every locator has a test. Signature work that is not tested against a real build is a guess with a version number.
