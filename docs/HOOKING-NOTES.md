# Gateway hook — current status and how to finish it

_Written 2026-12-03 from on-disk analysis of the installed Phoenix build. Reads the `Discord.exe`
file only; no live-process inspection._

## What we know

- The installed build **auto-updates**. Between two runs the same day the exe changed
  (494 MiB → 488.4 MiB, 1 990 296 functions, base `0x140000000`), and its fingerprint with it.
  Anything pinned to a fixed address is stale the moment Discord updates — which is the whole
  reason the loader resolves the manifest at runtime instead of hardcoding offsets.

- The `gateway.frame` locator (`uses_str: ["RESUMED", "json"]`) is **fragile across builds**:
  - On the earlier build it resolved to `0xb458fe0`, which is inside a *checkout* function
    (`crates/client/src/ops/premium_apps_checkout.rs`) — the wrong function. That build counted
    `frames: 0`: the hook was installed somewhere gateway traffic never reaches.
  - On the current build it resolves to a single function `0xaf71980..0xaf7377d`, which sits in the
    same code region as the gateway compression setup (`0xaf798e0`, the only function that
    references `zlib-stream`/`zstd-stream`). That is plausibly a real gateway-transport function.

- A run on the current build **seeded `config.json` (13:01) but never refreshed `status.json`**
  (still from the previous run). The most likely explanation is that the launcher raced Discord's
  self-update (the exe was rewritten at 13:02) and never completed injection — not a gate refusal
  and not a wrong-function problem. A clean run, with no update in flight, is needed.

## The one thing only a live run can settle

Whether `0xaf71980` is the function that is handed each inbound frame's JSON, and **what its
calling convention is**. The loader now logs this on the first call (addresses and lengths only,
never frame contents):

```
first gateway frame intercepted: the hook is live. frame_bytes read N bytes, looks like json=true;
  args out=.. session=.. data=.. first=.. second=.. a4=.. a5=.. a6=..
```

- If that line appears with `looks like json=true` → the function and the `FrameBytes` shape are
  right; turn a plugin on and watch `counters.frames` climb.
- If it appears with `frame_bytes could NOT read the third argument` → right function, wrong
  argument shape: the `args ...` dump gives the real layout to fix `frame_bytes`/`on_frame`.
- If it never appears but `hooked gateway.frame ... now [ff 25 ..]` did → the patch landed but the
  function is never called on the live path: pick another candidate (see below).

## Clean-run procedure

1. Close Discord fully and wait for any auto-update to finish (watch that `Discord.exe`'s
   modified-time has stopped changing).
2. `endcord-launch --restart`
3. Keep Discord open ~15 s so the gateway connects and frames arrive.
4. Read `%APPDATA%\EndcordPhoenix\logs\endcord.log` — the lines above tell you exactly where it is.

## If `0xaf71980` turns out wrong — grounded candidates (current build)

From the gateway source files (`crates/gateway/src/transport.rs`):

| function | neighbours in panic locations | guess |
| --- | --- | --- |
| `0x5a64870..0x5a6a124` (~23 KB) | `client/connection.rs`, `dispatch_batch.rs`, gateway transport | inbound frame → dispatch batch |
| `0x630a1b0..0x6314dcc` (~44 KB) | alloc slice/vec, gateway transport | frame assembly / decompression |
| `0x636caa0..0x636e401` (~6.5 KB) | gateway transport only | — |

Strong single-match string anchors on the current build:
`INVALID_SESSION` → one function `0x6cf1d80` (an opcode-name enum (de)serializer — referenced by
the dispatcher, probably not the per-frame handler). `zlib-stream`/`zstd-stream` → `0xaf798e0`
(compression setup).

**Do not** point the hook at an unverified hot function with a guessed ABI: a wrong calling
convention can crash Discord on start, which is worse than "no gateway features." Confirm with the
first-call arg dump first.

## HTTP transport (for the HTTP hook, next)

`crates/http/src/transport.rs` functions on the current build:
`0x5f72fa0`, `0x6746950`, `0xf53b3a0` (+ `net-seam/src/context.rs`), `0xf53f005`
(+ `net-seam/src/response.rs`), `0xf540030`, `0xf540a50`, `0xf541ad0`.
`resume_gateway_url` is loaded by four functions around `0xa408960`/`0xf3f8410` (READY/session
handling). These are the starting points for locating Discord's request builder.
