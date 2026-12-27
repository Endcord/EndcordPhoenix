# Native customization witnesses

Read-only x64 probes, 2026-12-27. The six targets were Linux Stable 2.0.102204, PTB 2.0.102199,
Canary 2.0.102221 and Windows Stable 2.0.102170, PTB 2.0.102154, Canary 2.0.102221. Stable and PTB
use the same executable within each platform. No new native sites were installed or called.

Run `target/release/examples/native_witnesses <exe>` with these groups:

```text
palette=mana-gpui/src/palette.rs
theme=mana-gpui/src/theme.rs
mix=mana-gpui/src/theme_mix.rs
window=mana-gpui/src/window_theme.rs
tokens=mana-gpui-tokens/src/tokens/themes.rs
app_theme=discord-desktop-platform/src/app_theme.rs
saved_themes=discord-desktop-platform/src/saved_themes.rs
custom_editor=discord-desktop-user-settings-view/src/custom_theme_editor.rs
font=mana-gpui/src/fonts.rs
icon_token=mana-gpui-tokens/src/icons.rs
icon_widget=mana-gpui/src/components/icon.rs
overlay=discord-desktop-app-api/src/overlay.rs
controller=discord-desktop-overlay/src/overlay/controller.rs
layer=discord-desktop-overlay/src/overlay/panels/layer.rs
host_bridge=overlay-host/src/bridge.rs
workspace_draw=discord-desktop-workspace/src/nav/overlay_draw.rs
pcm=audio/src/pcm.rs
playback=discord-desktop-platform/src/playback.rs
engine_sounds=discord-desktop-platform/src/engine_sounds.rs
sounds=discord-desktop-platform/src/sounds.rs
file_source=audio-device/src/file_source.rs
audio_player=discord-desktop-features-ui/src/features_ui/audio_player.rs
```

All counts below are functions with known bounds. A suffix may match a longer crate path; the PCM candidate
on Linux Stable is in `playback-audio/src/pcm.rs`.

| Group | Linux Stable/PTB | Linux Canary | Windows Stable/PTB | Windows Canary |
|---|---:|---:|---:|---:|
| palette | 3 | 4 | 3 | 4 |
| theme | 8 | 8 | 9 | 9 |
| mix | 1 | 2 | 1 | 2 |
| window | 7 | 7 | 10 | 10 |
| tokens | 2 | 2 | 2 | 2 |
| app_theme | 16 | 6 | 16 | 6 |
| saved_themes | 3 | 3 | 3 | 3 |
| custom_editor | 7 | 5 | 7 | 5 |
| font | 8 | 8 | 7 | 7 |
| icon_token | 40 | 41 | 40 | 41 |
| icon_widget | 3 | 4 | 3 | 4 |
| overlay | 1 | 1 | 1 | 1 |
| controller | 15 | 15 | 15 | 15 |
| layer | 13 | 13 | 13 | 13 |
| host_bridge | 0 | 0 | 2 | 2 |
| workspace_draw | 17 | 18 | 18 | 18 |
| pcm | 1 | 1 | 1 | 1 |
| playback | 0 | 0 | 0 | 0 |
| engine_sounds | 1 | 1 | 1 | 1 |
| sounds | 4 | 3 | 4 | 4 |
| file_source | 1 | 1 | 1 | 1 |
| audio_player | 3 | 3 | 3 | 3 |

## Palette, font and icon packs

The mix group calls the palette group on all six images: one distinct caller and target on Stable/PTB,
two on Canary. Disassembly of the Linux Stable mix candidate shows thread-local state and a caller-provided
output, rather than a proven writable global palette. No decoded call from the saved-theme or custom-editor
groups to that palette establishes a mutation or restoration boundary. The window-theme group is reached
by eight theme callers on Windows; the existing settings icon read does not grant writes. No stable token
identities or complete theme lifetime have been verified.

Three icon-token callers reach one icon-widget target on every image, and one function overlaps both groups.
None proves an SVG replacement or font registration contract. Native font replacement, icon packs, palette
overrides and theme import/export remain disabled. Local bitmap text in the media API is independent.

## Overlay and PCM

The native overlay controller and drawing groups exist on both platforms, but the overlay-host bridge has
two known functions on Windows only. There is no decoded ownership chain from a registered third-party element
to a host layer with a verified teardown rule. The existing click-through Windows pet windows are independent of
that backend. Their validation now bounds each spec to 16 KiB, IDs to 64 bytes, palettes to 64 entries, five
16x16 frame grids, and eight follow IDs. The renderer admits at most 16 active pets and a 16-entry nonblocking
queue, with 32 registration attempts per second. Releasing a handle clears its active slot even when the queue
is full; stale queued adds are ignored. Invalid JSON is refused without logging its fields. Linux pet support
remains unavailable. The bounds and stop lifecycle are exercised with synthetic input and the shipped Oneko
QuickJS plugin; no live Windows overlay test was performed.

The PCM group has one small function (167 bytes on Linux, 174 on Windows) per build. The playback source
group has no candidate with known bounds. Exactly one sound caller reaches the engine-sounds group on each
image, but none proves sample format, ownership, scheduling or stop semantics. Existing allowlisted remote
sound playback does not establish a safe raw PCM device or mixer interface. No new sound player or arbitrary
overlay API was installed. New media and theme surface checks should be added only once their own contracts
are measured. The compatibility checker still covers the shipped native hooks, not these research leads.
