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
