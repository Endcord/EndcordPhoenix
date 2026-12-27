# Hooking notes

From reading the installed `Discord.exe` on 2026-12-03, on disk only, without inspecting the live process. The gateway
hook has since been verified on the real build. These notes are for the next build that breaks it, and for the HTTP
hook.

## The build moves

The installed build updates itself. Between two runs on the same day the exe changed from 494 MiB to 488.4 MiB
(1 990 296 functions, base `0x140000000`), and its fingerprint changed with it. Anything pinned to a fixed address is
stale as soon as Discord updates, which is why the loader resolves the manifest at runtime.

## `gateway.frame`

The locator (`uses_str: ["RESUMED", "json"]`) is fragile across builds.

- On the earlier build it resolved to `0xb458fe0`, inside a checkout function
  (`crates/client/src/ops/premium_apps_checkout.rs`). That build counted `frames: 0`: the hook was installed where
  gateway traffic never goes.
- On the 2026-12-03 build it resolved to one function, `0xaf71980..0xaf7377d`, in the same code region as the gateway
  compression setup (`0xaf798e0`, the only function that references `zlib-stream` and `zstd-stream`). That made it a
  plausible gateway transport function.

A run on that build wrote `config.json` (13:01) but never refreshed `status.json`. The likeliest cause is that the
launcher raced Discord's self-update (the exe was rewritten at 13:02) and never finished injecting. It was neither a
refused build nor a wrong function.

## Checking a live run

On its first call the detour logs its arguments, addresses and lengths only, never the frame's contents:

```
first gateway frame intercepted: the hook is live. frame_bytes read N bytes, looks like json=true;
  args out=.. session=.. data=.. first=.. second=.. a4=.. a5=.. a6=..
```

- With `looks like json=true`, the function and the `FrameBytes` shape are right. Turn a plugin on and watch
  `counters.frames` climb in `status.json`.
- With `frame_bytes could NOT read the third argument`, it's the right function with the wrong argument shape. The
  `args` dump gives the real layout to fix `frame_bytes` and `on_frame`.
- If the line never appears but `hooked gateway.frame ... now [ff 25 ..]` did, the patch landed on a function the live
  path never calls. Pick another candidate (below).

For a clean run:

1. Close Discord fully and wait for any update to finish, until `Discord.exe`'s modified time stops changing.
2. Run `endcord-launch --restart`.
3. Keep Discord open for about 15 s so the gateway connects and frames arrive.
4. Read `%APPDATA%\EndcordPhoenix\logs\endcord.log`.

Don't point the hook at an unverified hot function with a guessed calling convention. A wrong one can crash Discord on
start, which is worse than having no gateway features. Confirm it with the first-call dump first.

## Other candidates (2026-12-03 build)

From the gateway's source file `crates/gateway/src/transport.rs`:

| Function | Neighbours in panic locations | Guess |
|---|---|---|
| `0x5a64870..0x5a6a124` (~23 KB) | `client/connection.rs`, `dispatch_batch.rs`, gateway transport | inbound frame to dispatch batch |
| `0x630a1b0..0x6314dcc` (~44 KB) | alloc slice/vec, gateway transport | frame assembly or decompression |
| `0x636caa0..0x636e401` (~6.5 KB) | gateway transport only | |

Single-match string anchors on that build: `INVALID_SESSION` gives `0x6cf1d80`, an opcode-name enum (de)serializer that
the dispatcher references, probably not the per-frame handler. `zlib-stream` and `zstd-stream` give `0xaf798e0`, the
compression setup.

## HTTP transport

`crates/http/src/transport.rs` functions on the same build: `0x5f72fa0`, `0x6746950`, `0xf53b3a0` (with
`net-seam/src/context.rs`), `0xf53f005` (with `net-seam/src/response.rs`), `0xf540030`, `0xf540a50` and `0xf541ad0`.
`resume_gateway_url` is loaded by four functions around `0xa408960` and `0xf3f8410` (READY and session handling). These
are the places to start looking for Discord's request builder.

## Unmeasured surfaces (2026-12-27)

The local x64 Stable/PTB/Canary Linux and Windows executables were inspected with `examples/paths`, not launched.
The channel versions were Linux 2.0.102204/102199/102221 and Windows 2.0.102170/102154/102221. A source-path reference
is only a starting point for disassembly, not a proof of the function's arguments or return type.

| Source path suffix | Linux Stable/PTB, Canary | Windows Stable/PTB, Canary |
|---|---:|---:|
| `client/src/ops/messages.rs` | 158, 256 | 180, 288 |
| `http/src/routes/messages.rs` | absent, 5 | absent, 5 |
| `chat/context_menu.rs` (desktop-chat) | 54, 46 | 54, 47 |
| `ui/view_tree/context_menus/workspace.rs` | 6, 6 | 6, 6 |
| `mana-gpui/src/palette.rs` | 6, 8 | 6, 8 |
| `mana-gpui/src/theme.rs` | 8, 8 | 9, 9 |
| `gpui_platform_linux/src/linux/x11/window.rs` | 228, 231 | n/a |
| `gpui_platform_linux/src/linux/wayland/window.rs` | 209, 212 | n/a |

Counts are references to source paths, not unique functions. In particular:

- Message history: the route file is visible in Canary only. The client operations file alone does not distinguish an
  HTTP list response from a gateway or cached message. Wait for a caller that proves the request route, channel ID,
  response lifetime and ownership on both platforms. `http.onResponse` still only reaches the profile parser.
- Context menus: the chat, pane and workspace builders have distinct paths; sharing the existing message-menu ABI
  would be a guess. User, channel and guild registrations return `null` until their own builders and target layouts
  are verified.
- Linux windows: `_NET_WM_PID` and `_NET_WM_NAME` occur on all three Linux builds. These X11 properties alone do not
  establish main-window ownership, especially for XWayland. A title implementation must identify its own window and
  restore only the override it actually installed. The Wayland window path is separate. Title and Oneko stay disabled.
- Themes: the palette and theme paths occur in all six builds. The existing per-message color locator is not a
  general palette accessor. Wait for token identities, layout and a verified restoration path before exposing overrides.

No new native sites are installed for these surfaces. The compatibility checker covers the hooks that actually ship,
not the source-path leads above.

### Call graph follow-up

`cargo run --release -p endcord-sigscan --example native_witnesses -- <exe> ops=client/src/ops/messages.rs route=http/src/routes/messages.rs state=state-core/src/domains/messages.rs transport=http/src/transport.rs before=str:before after=str:after around=str:around`
counts distinct functions with known bounds, overlapping labels and decoded calls between them. ELF call slots are resolved
from the file, not live memory. Indirect dispatch, inlining and source-free functions can still hide edges.

On the six versions above, Stable/PTB each have 69 Linux or 74 Windows message-operation functions. Canary has 76 or 78,
respectively. The route group has no candidates on Stable/PTB and two on either Canary (roughly 0.9 to 1 KiB each). The
pagination literals `before`, `after` and `around` converge on the same large Stable/PTB function (47,904 bytes on Linux,
50,907 on Windows). Disassembly also labels it with unrelated client operations such as game art, invites and activity
frames. On Canary the three literals instead share a caller of a mixed message/invite/outbox function. No decoded call
between these candidates and the route or state group was established. This is not a list-response boundary; neither a
JSON buffer lifetime nor the ownership of a cached message list has been established.

Further groups, using the corresponding `name=<source suffix>` arguments:

| Source suffix | Linux Stable/PTB, Canary | Windows Stable/PTB, Canary |
|---|---:|---:|
| `discord-desktop-profile/src/nav/user_menu.rs` | 21, 20 | 20, 19 |
| `discord-desktop-channel-list/src/channel_menu.rs` | 53, 54 | 53, 54 |
| `discord-desktop-channel-list-view/src/guild_menu.rs` | 13, 13 | 13, 13 |
| `discord-desktop-profile-view/src/roles.rs` | 1, 1 | 1, 1 |
| `discord-desktop-profile-view/src/edit_image.rs` | 5, 5 | 5, 5 |
| `discord-desktop-chat/src/chat/pane_attach_menu.rs` | 1, 2 | 1, 2 |
| `discord-desktop-profile/src/nav/activity_card.rs` | 32, 42 | 32, 42 |
| `discord-desktop-expressions/src/expression_picker_refresh/options_menu.rs` | 4, 4 | 4, 4 |
| `discord-desktop-app-api/src/menu.rs` | 220, 220 | 220, 220 |
| `discord-desktop-chat/src/chat/composer.rs` | 29, 30 | 29, 34 |
| `client/src/ops/drafts.rs` | 6, 6 | 6, 6 |
| `discord-desktop-chat/src/chat/selection.rs` | 19, 19 | 19, 19 |
| `discord-desktop-chat/src/chat/root_focus.rs` | 4, 4 | 4, 4 |
| `discord-desktop-app-api/src/nav/conversation_focus.rs` | 2, 2 | 2, 2 |
| `discord-desktop-conjure-view/src/features_ui/conjure/reply_bar.rs` | 0, 3 | 0, 3 |
| `mana-gpui/src/palette.rs` | 3, 4 | 3, 4 |
| `mana-gpui/src/fonts.rs` | 8, 8 | 7, 7 |
| `mana-gpui-tokens/src/icons.rs` | 40, 41 | 40, 41 |

These are candidates with known bounds, not proven builders. No decoded link to the shared menu API established an
owned menu or typed target argument for any new surface. The role and attachment groups sometimes have one function,
but their size alone cannot determine what they return. The composer, focus, selection and draft groups did not expose a
verified selected-channel or reply-target accessor. Reading a last observed message or typing event does not establish
focus. In Windows builds several composer, icon, activity and message-menu functions call the same 366 to 367 byte theme
function. It is the existing `theme_of` used by native settings to *read* an icon colour, not a new palette setter. No
font replacement, stable token layout or reversible palette mutation was measured. On Linux these cross-calls are not
established by this probe. Leave all new surfaces unavailable until the missing ownership and layout witnesses exist.

### Ownership and argument follow-up

The next pass disassembled the same six executables. `native_witnesses` accepts `rva:`, `callees:` and `callers:` groups
for a known function start. `callers:` checks candidates from the call index against decoded instructions. It cannot
recover arbitrary indirect calls. These probes are diagnostic only; the reported addresses are not new hook sites.

**HTTP and message cache.** Both Canary route candidates begin by branching on a byte at offset `0x370` of their second
argument, construct a route from two words after the first field and write the literal `flags` into a five-byte buffer.
They initialize an owned future state, then call a poll adapter with an inner pointer/vtable and branch on a pending
sentinel before dropping the temporary state. This is not a buffer/length JSON response parser. The earlier pagination
anchor is in a broad dispatcher, not this route body. The Stable/PTB cache group additionally contains a VecDeque source
witness; Canary's two state-domain functions call container helpers (the Windows second function calls a BTreeMap
routine). Neither establishes a GET-list response origin, a selected channel or the lifetime of an owned result. The
fetched-history/HTTP response hook remains off.

**Composer, draft, focus and selected channel.** All six short conversation-focus candidates have the same recognizable
shape: copy five words from the second argument, atomically retain a shared object, form a stack state and call an
adapter with that state. Its byte discriminator moved from `0x418` to `0x420` in Canary on both platforms. No decoded
caller to this short adapter was recovered on any of the six images; the larger function in the same file also carries
conversation, discovery and Tokio watch paths. Neither proves which word is the selected channel, whether the UI is
foreground, or when the asynchronous state is committed. Draft candidates also carry client/cache-lock and i18n or
soundboard paths. Their presence does not identify a safe unsent-text read. Stable/PTB lack the reply-bar source group
found in Canary. No draft/composer/reply/selected-channel API was enabled.

**Menus and native UI.** The already-verified message menu body calls 106 distinct known-bound functions on Linux
Stable/PTB, 102 on Linux Canary, 87 on Windows Stable/PTB and 84 on Windows Canary. Counting how many of those targets
are also called from other candidate source groups gives:

| Group | Linux Stable/PTB | Linux Canary | Windows Stable/PTB | Windows Canary |
|---|---:|---:|---:|---:|
| User menu | 12 | 13 | 9 | 11 |
| Channel menu | 13 | 14 | 13 | 14 |
| Guild menu | 11 | 11 | 11 | 11 |
| Attach menu | 13 | 14 | 7 | 8 |
| Activity | 17 | 17 | 15 | 15 |
| Picker options | 9 | 9 | 2 | 2 |
| Profile roles | 2 | 2 | 2 | 2 |
| Composer buttons | 2 | 2 | 2 | 2 |
| Profile overflow | 3 | 3 | 3 | 3 |

These are shared callees, not equivalent builder signatures. On the four images with recorded exact helper addresses
(Linux Canary and three Windows channels), the attachment candidate actually calls both the message menu's existing
ID builder and growth helper; user/channel candidates call the growth helper but not that ID builder. The Stable/PTB
Linux probe compared the relocated message builder's complete callee set, not guessed helper addresses. The attachment
function also carries GPUI `entity_map.rs`; Canary has a second candidate referencing `pane_context_menu.rs` and
`app.rs`. The singleton role function shares `guild_role_connections.rs` (and Canary `guild_admin.rs`). Growth and
ID helpers demonstrate shared internals, but are not proof that the outer function returns an owned menu Vec, uses
MessageContextMenuInput, or captures a stable typed target. No user/channel/guild/role/attachment/activity/picker
registration, chat button or profile/member render hook was added without those argument and ownership witnesses.
