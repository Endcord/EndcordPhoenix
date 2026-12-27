# Roadmap

Written 2026-11-27 against Discord Phoenix 0.1.0.2208 on Windows x86-64, updated 2026-12-27.

Endcord Phoenix is not a port of Endcord, and the client forces that. Phoenix has no JavaScript engine and no CSS. Of
Endcord's 482 plugins, 267 (55%) rewrite Discord's JavaScript and 173 (36%) more look its internals up through webpack,
so neither group has anything to attach to. 26 (5%) need only behaviour (gateway events, request rewriting, commands)
and run on the engine as it stands. Everything else is re-implemented natively, feature by feature, or stays in
[Endcord](https://endcord.com) on the web client, which keeps working as long as that client is JavaScript. The 123
built-ins are listed in [PLUGINS.md](PLUGINS.md).

## What the client is

Measured by reading the installed build, without running it.

- One `Discord.exe` of 494 MiB, 45 files in the install. There is no modules directory, so an update replaces
  everything.
- 307 MiB of `.text`, 2,027,231 functions in the exception table, 181 MiB of read-only data.
- The UI is GPUI (Discord's own `gpui-pre` 0.3.11) drawing through wgpu 30. Styles are Rust, not CSS.
- The source is a Rust monorepo, `libdiscord`: `crates/client` (gateway, http and state, shared with mobile),
  `discord-desktop` (nav, chat, ui, voice, kit), `discord-desktop-platform`, and an `ops-*` crate per feature.
- No scripting: no V8, QuickJS, JavaScriptCore, boa, deno_core, wasmtime or CEF.
- WebView2 is present, but only for Activities, the Turnstile captcha and age verification, never for Discord's own UI.
- `accesskit` 0.25 exposes a semantic tree of the UI, and `rpc_ipc.rs` serves a local RPC port (the install's
  `app.port` holds the port and token).

## What sigscan finds in it

`cargo run --release --example anchors -- <Discord.exe> <text>...` reports what a locator would match, reading only.
Against the real build:

- The gateway event table. Two functions load both `MESSAGE_CREATE` and `TYPING_START`, and nothing else loads both.
  That intersection is the dispatch anchor.
- Any source file's functions. Every `panic!` stores its file path as a pointer and length in data, and the code loads
  that pair, not the text. `str_table` collects all 405,415 of them in 23 ms, and `functions_in_file` walks back to the
  code: `client/src\ops\typing.rs` gives 5 functions, `gateway/src\transport.rs` 12 and `client/src\command.rs` 4. This
  is the strongest locator there is, because the paths come from Discord's own source layout rather than from a guess.

Both were wrong until they were measured. A plain reference search found none of the panic paths, because the reference
points at the fat pointer in data, not at the text. Assume every locator is wrong until it has run against a real build.

## Phase 1: locate reliably and fast (done)

The one-pass index was the gap. `references_to` rescanned all 307 MiB of code per target, so one anchor cost 3 to 55
seconds. That was fine for the tool and hopeless for a loader at startup.

- `XrefIndex` (`crates/sigscan/src/xref.rs`) makes one pass over the code and collects every RIP-relative reference and
  `E8` call into two tables sorted by target, so a lookup is a binary search. Its decoding matches the linear
  `references_to` and `calls_to` byte for byte, checked against the crate's own binary in file and mapped layouts
  (`tests/xref_index.rs`). On a 0.3 MiB binary the index builds in about 0.3 ms and all locators resolve in tens of µs.
  The 494 MiB build still has to be measured on a legitimately obtained copy.
- Locators are data, a JSON manifest (`crates/sigscan/src/locator.rs`). Each is an intersection of constraints:
  `uses_str`, `uses_string`, `in_file` and `via_stub`. `via_stub` follows a call shape: the function a named caller
  reaches as the second of two consecutive calls, where the first callee is a small stub whose own first call is the
  result. That is how Phoenix's blocked page and its access read are told apart from everything else.
- A locator that doesn't resolve to exactly one function fails. `Many`, `None` and `Empty` are all failures, never a
  guess. Guessed leaf bounds are carried on `Function.guessed` so the report can flag them, and `functions_in_file`
  still filters out absurd spans by requiring the length immediate.
- The `report` tool (`crates/sigscan/examples/report.rs`) runs a manifest over a whole build, prints each main
  locator's function or why it failed, and exits non-zero if any failed, so CI can check a new Phoenix version.

## Phase 2: get in (done)

- `hook` (`crates/hook`): x86-64 inline hooks. `plan` takes the first whole instructions a 14-byte jump covers, and
  refuses a function that returns too soon or branches into the patch. `relocate` re-encodes them for a trampoline with
  `iced-x86`, fixing up relative branches and RIP-relative operands. The Windows half allocates the trampoline within
  rel32 reach and writes the jump. Tested by hooking hand-assembled functions in this process and running them
  (`tests/install.rs`).
- `launcher` (`crates/launcher`): starts Discord suspended, writes the DLL path into it, runs a remote `LoadLibraryW` and
  then `endcord_init`, all before Discord's main thread, then resumes it. `--dry-run` loads and initialises in a Discord
  that is ended instead of resumed, so a build can be checked without running the client. Tested end to end against a
  stand-in exe with the real loader (`tests/launch.rs`): it gets in, is refused as a stranger, and the program still
  runs.
- `loader` (`crates/loader`, builds `endcord.dll`): reads Discord's image in memory and resolves the manifest, cached
  per build under its PE fingerprint (the cache is ignored unless the bytes still match). It runs `EngineThread` with a
  Phoenix `Host`, hooks the gateway, and keeps `status.json` current as plugins and settings change on disk.
- A locator that doesn't resolve to exactly one function is left unhooked and named in `status.json` and on the
  Endcord page; the rest still runs. If nothing at all can be hooked, the loader stays out and Discord runs plain.

The gateway hook is verified on the real build. [HOOKING-NOTES.md](HOOKING-NOTES.md) has how to check it on a live run
when a new build breaks it.

## Phase 3: the request API (partly done)

The request API is in: `http.onRequest`, `http.onResponse` and `ctx.discord.request` (`crates/runtime`). Direct Discord
requests are limited to the built-in Custom Profile's approved #profiles operations; they require explicit consent.
Third-party `net.fetch` uses separately reviewed exact external hosts, never the Discord session. Some requests are hooked on the live client, each at a function found by its shape
and cached per build ([ARCHITECTURE.md](ARCHITECTURE.md#requests) lists them):

- Typing. Phoenix's `typing` command calls one function in `client/src\ops\typing.rs`. The loader asks the plugins
  about `POST /channels/{id}/typing` there, and skips the function when they block it. Silent Typing is that plugin.
- The content of messages you send and edit, your voice state, attachment names, and the profiles you open. The edit
  hook reads the channel and message IDs beside the update body's content and patches only the call that turns it into
  JSON; returning false leaves an edit unchanged.
- The profile parser, attachment serializer and message serializer are hooked on Linux and Windows. The serde hooks
  follow the struct argument even when newer builds pass a hidden result pointer first.

What's left is broader interception: `http.onResponse` only reaches the hooked profile parser, message history responses
are not hooked, and outgoing hooks only cover these sites. Arbitrary request and response interception still waits for a
stable hook on Discord's HTTP client.

## Phase 4: settings in a separate window (retired)

A control-panel window (WebView2, a tray icon, `Ctrl+Shift+E`) carried Endcord's settings while nothing could be drawn
inside Discord yet. Once phase 5 put the settings in Discord's own User Settings, the window had no job left and was
removed on 2026-12-05. That leaves one place for settings, no second program running and no WebView2 dependency.

## Phase 5: UI inside Discord, kept small (in progress)

Planned from reading the build, then checked in a live Discord. The sidebar and the first switch-only pages ran on
2026-12-05, and [SETTINGS-PAGE.md](SETTINGS-PAGE.md) has the checklist for the rest.

- Done: an "Endcord Settings" group in Discord's User Settings with Endcord, Plugins, Updater, and Custom Profile while
  CustomProfile is on. It is located by the shape of the code, so new builds are mapped again rather than refused.
- Done: each row opens its page inside Discord's settings view, laid out like Discord's own settings: a header card with
  buttons, then sections of cards with switch rows, button rows, drop-downs, text fields and notes. That covers plugins
  and their options, update options, relaunch and safe mode. On by default on any build where its 25 builders are found
  with their code unchanged. Otherwise a click opens Endcord's folder.
- Done: `endcord-launch` checks GitHub releases before it starts Discord and installs a newer one. Pushing a tag
  publishes a release.
- The old file-based theme approach was retired on 2026-12-08. A native palette library still needs measured GPUI
  integration, not QuickCSS pretending to affect Rust widgets. Portable preferences now have local export/preview/import
  in the launcher with a safe format and undo file. Diagnostics stay in the Endcord page.
- Done: the page builders are found by the shape of their code (`shape.rs`, `native_map.rs`), so the pages follow new
  builds instead of being refused.

Reading the UI can go through AccessKit's tree. Drawing in it means hooking GPUI's element tree. New plugin surfaces
should share registrations and verified builders, with independent capability checks per native hook. Settings already
support plugin-owned tabs, drafts and scoped actions, plus multiline/password inputs. The message context menu supports
channel filters; other surfaces still need measured builders.

## Phase 6: hold up when things go wrong (done)

- A crash guard turns off the feature a crash happened in, on that build (`guard.rs`). Starts that end early three
  times in a row run once with plugins off and name the suspects (`boot.rs`).
- Each plugin has its own QuickJS runtime, its own time and memory limits, the permissions it declares, a storage cap
  and six request slots. Secrets are redacted from logs and errors.
- The updater checks every file against `SHA256SUMS` and the PE headers, keeps the version it replaced, and can go back.
- The parsers are tested against damaged ELF, Mach-O and PE images, field by field, and must never panic.

## Phase 7: Linux, with other platforms set aside

- Windows x86-64 and Linux x86-64 are the release targets. Linux has the full loader, native pages, Message Logger
  hooks and launcher on installed Phoenix builds.
- macOS, Android and iOS are set aside for now. The scanner/hook groundwork stays in the tree, but those targets aren't
  built, tested or released. `docs/PLATFORMS.md` says what would be needed later.
- Windows on ARM, 32-bit and big-endian images aren't supported.

## Next platform work

- Find and measure the native user/channel/server context menus, chat buttons and profile sections. Reuse the registration
  model instead of cloning platform code. Keep unavailable surfaces explicit.
- Extend the observed state layer with selected channel, focus, draft and reply target only when there are reliable native
  witnesses. Members, roles and layout metadata are observed now; message history needs its own measured entry point,
  and last typing is not selection.
- Native palette overrides and theme library: expose stable color tokens before allowing theme packs. Keep signed updates,
  rollback and compatibility checks intact. No arbitrary memory patches from third-party plugins.
- The TypeScript SDK, bounded static image codecs and local bitmap drawing are available. Animated images, audio and native UI slots remain separate work. Local preference
  export already works; cloud sync and other clients' import formats are separate work.
- Stable/PTB/Canary Windows/Linux x64 package pin checks guard native features. macOS/ARM64 need their own tested loader,
  not just a successful compile.

## Not doing

- Porting the 267 patch plugins or the 173 webpack plugins. There is no JavaScript to patch and no module graph to
  search. Re-implement the features that earn it.
- A CSS stylesheet engine. GPUI styles in Rust, and a stylesheet has nothing to apply to. Native palette overrides still need measurement.

## Rules

- Clean-room: no code from Sunbird or any other Phoenix project. Ideas from their documentation only.
- Phoenix binaries come from Discord's own servers, or from a copy whose Authenticode signature is valid, is Discord
  Inc.'s, and has nothing appended after the certificate table.
- Every locator has a test. Signature work that isn't tested against a real build is a guess with a version number.
