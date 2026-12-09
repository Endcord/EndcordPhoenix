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
