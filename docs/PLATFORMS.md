# Platforms

## Loader and launcher

Windows x86-64 and Linux x86-64 are the desktop release targets. Feature availability depends on the Phoenix build. The macOS code builds
and CI runs its tests there, and a release tag also builds a macOS ARM64 preview (`libendcord.dylib`, `endcord-launch`,
`endcord-check`), attached to the workflow run rather than the release.

### Windows

Full. `endcord-launch` starts Discord Phoenix suspended, injects `endcord.dll` and calls `endcord_init` before
Discord's main thread runs. The loader resolves the manifest, hooks what it found, runs the plugin engine and the
in-Discord pages, and writes `status.json`. Home: `%APPDATA%\EndcordPhoenix`.

### Linux

Full on x86-64. `endcord-launch` finds Discord Phoenix in common install paths (including official Canary/PTB/Stable
`~/.config/discord*/phoenix-*/bin/discord-phoenix` and `~/.local/opt/discord-phoenix/bin/discord-phoenix`) or takes
`--exe <path>`, adds `libendcord.so` to the end of `LD_PRELOAD` and passes `ENDCORD_HOME`; `--install`, `--uninstall`,
`--restart`, `--plain`, `--reset-guard`, `--no-update`, `--check-update` and `--rollback` work as on Windows. Set
`ENDCORD_REPORT_ONLY=1` to keep hooks off, or `ENDCORD_NATIVE_PAGE=0` to open Endcord's folder from the sidebar instead
of drawing the in-Discord pages. For official versioned installs, `--restart` only stops processes under the same channel install root.

The library's constructor takes itself out of `LD_PRELOAD` so Discord's child processes start without it, resolves the
mapped image base via `dl_iterate_phdr`, installs the `sigaction` crash guard (`SIGSEGV`/`SIGBUS`/`SIGILL`/`SIGFPE`)
and all manifest/settings/native-page/GPUI-keyboard hooks (Wayland and X11, plus F8 hide toggle) before `main` runs,
and starts the plugin runtime with settings, storage, timers, logs, gateway events/rewrites, `net.fetch` through `curl`,
desktop notifications (`notify-send`), clipboard (`wl-copy`/`wl-paste`, `xclip`, `xsel`), links (`xdg-open`), cached
sounds (`pw-play`, `paplay`, `ffplay`, `mpv`), and auto-updates from GitHub releases. Home:
`$XDG_DATA_HOME/EndcordPhoenix`, else `~/.local/share/EndcordPhoenix`.

Run `endcord-check --full <path>` with the checker built for the target platform. The release workflow checks official Stable and PTB packages. Canary has a separate early-warning workflow.

### macOS

Blocked. Discord Phoenix is signed with the hardened runtime, so dyld ignores `DYLD_INSERT_LIBRARIES` for it, and
Endcord doesn't re-sign or modify Discord. `endcord-launch` says so. With `--exe` it still sets the variable, for a
build that allows it (`com.apple.security.cs.allow-dyld-environment-variables` and
`com.apple.security.cs.disable-library-validation`); there the loader behaves as on Linux and finds the executable
with `_NSGetExecutablePath`. Home: `~/Library/Application Support/EndcordPhoenix`.

### Android and iOS

The pieces below Discord are there: sigscan reads ARM64 ELF and Mach-O, `hook` installs ARM64 hooks (on iOS it fails
cleanly, since no new executable memory is allowed), and CI checks both crates and `common` for `aarch64-linux-android`
and `aarch64-apple-ios`. The plugin runtime doesn't build for them yet: rquickjs ships prebuilt QuickJS bindings for
desktop targets only, and generating them needs its `bindgen` feature, which adds dependencies. A port would reuse
`running.rs` (engine, plugin folder, status, watch thread), `scan.rs`, `check.rs`, `net.rs` with a backend for the
platform, and the home from `endcord_common::data_folder`. What it lacks is a way into Discord's process. Android apps
fork from zygote, so `LD_PRELOAD` never reaches them; iOS passes no environment to an App Store app and loads only libraries
signed into it. The usual route is to repackage the APK or re-sign the IPA with the library added. Endcord won't
patch, repackage or re-sign Discord's apps, so a port waits for a way in that leaves Discord's package as it is.

## Binary formats and hooking

What `sigscan` can read and `hook` can patch outside Windows x86-64, and what is still missing.

### sigscan

`Image::parse` tells PE, ELF and Mach-O apart by their magic. `Image::parse_for(bytes, layout, arch)` takes one slice
out of a universal Mach-O (`parse` takes the first). `image.format()` and `image.arch()` say what was read, and
`image.pointer(rva)` reads an 8-byte pointer the way the loader would leave it.

| | PE | ELF | Mach-O |
|-|-|-|-|
| Reads | PE32+, x86-64 | 64-bit little-endian, x86-64 and AArch64 | 64-bit, x86-64 and arm64, thin or universal |
| RVAs count from | ImageBase | the lowest PT_LOAD page | the __TEXT vmaddr |
| Sections | the section table | allocated section headers; the PT_LOAD segments when there are none, and always when mapped | every LC_SEGMENT_64's sections |
| Function bounds | exception table, with leaf guessing | the FDEs `.eh_frame_hdr` lists, else a scan of `.eh_frame` | LC_FUNCTION_STARTS, each up to the next |
| Pointers in a file | as stored | R_X86_64_RELATIVE and R_AARCH64_RELATIVE from DT_RELA applied | chained fixups decoded: DYLD_CHAINED_PTR_64, 64_OFFSET, ARM64E and the arm64e userland formats |

A mapped ELF or Mach-O starts at its lowest mapped address (the ELF header, at the load bias plus the lowest PT_LOAD
page; the Mach-O header) and runs to the end of its last segment. Its `image_base` is the address of the bytes, so a
pointer read from them minus `image_base` is an RVA, as with a mapped PE.

On AArch64 the reference scan and `XrefIndex` read `BL` as a call, and `ADRP` completed by an `ADD`, load or store
(up to 16 instructions later, until its register is overwritten or an unconditional branch), `ADR` and literal loads as
references, recorded at the first instruction. `functions_using_str` wants a `MOVZ` of the length within six
instructions, and `through_thunks` follows `B`.

Missing:

- 32-bit and big-endian images, and Windows on ARM PE.
- ELF: Android's packed relocations (DT_ANDROID_RELA, APS2) aren't decoded, so such a PIE read from its file shows 0 for
  its pointers; a mapped one is fine. DT_RELR and DT_REL keep the address in the file and need nothing. Symbol
  relocations (R_X86_64_64, R_AARCH64_ABS64) aren't applied.
- ELF without section headers (a mapped image, or a stripped file): only segments. A layout that keeps `.rodata` in the
  executable segment (old GNU ld without `-z separate-code`) hides its strings from `find_string`; lld and current ld
  keep them apart. A mapped image without PT_GNU_EH_FRAME has no function bounds.
- Mach-O: no fallback to `__unwind_info` when LC_FUNCTION_STARTS is missing. A function's end is the next start, so
  padding and data in code count as part of it. Chained fixups in the 32-bit, kernel and shared cache formats keep the
  file's bytes. A universal binary can only be read as a file.
- Leaf guessing (the `ret`/int3 padding heuristic) is x86-64 only, and the `via_stub` locator still reads `call rel32`
  only.
- `str_table` finds some pairs that aren't strings in ELF files, such as relocation entries and dynamic tags. Matching
  on the text, as `functions_in_file` does, drops them.

Tested on images built byte by byte in `crates/sigscan/tests` (`build/mod.rs` makes the ELF and Mach-O files), and
checked by hand against small no_std programs linked with rust-lld for Linux and macOS on both architectures, including
a Mach-O with chained fixups. No real Discord build for these platforms has been read.

### hook

- Windows x86-64: unchanged.
- Linux, Android and macOS x86-64 (`unix.rs`): the trampoline is an anonymous mapping tried at addresses 1 MiB apart
  out to 2 GiB on either side of the target (MAP_FIXED_NOREPLACE on Linux, a hint elsewhere), written read-write, then
  made read-execute. Linux patches through a read-write-execute window, so other code in the same pages keeps running.
  macOS keeps W^X: the pages go read-write (through a copy-on-write `mach_vm_protect` when __TEXT's maximum protection
  forbids it), then read-execute, so nothing may run in those pages during the write. Either way they end read-execute,
  whatever they were before. x86 needs no cache flush.
- macOS with the hardened runtime also needs `com.apple.security.cs.allow-unsigned-executable-memory` for the
  trampoline and `com.apple.security.cs.disable-executable-page-protection` to patch signed code.
- AArch64: `hook::aarch64` plans the 16-byte `LDR X16, #8; BR X16; address` patch and relocates the four instructions it
  covers (B, BL, B.cond, CBZ, CBNZ, TBZ, TBNZ, ADR, ADRP and literal loads rewritten to absolute forms through X16 or
  X17), tested on hand-encoded code. The same `unix.rs` installs it: the trampoline can be anywhere since every jump is
  absolute, the instruction cache is flushed after each write (`sys_icache_invalidate` on Apple, `DC CVAU`/`IC IVAU`
  on Linux), and the page size comes from the system, since Apple silicon uses 16 KiB pages and ARM Linux may use 16
  or 64. A hardened Discord would still need MAP_JIT and `pthread_jit_write_protect_np` for the trampoline, and iOS
  allows no new executable memory at all, so an install fails there with `Error::Memory`.
- Windows on ARM: `Hook::install` returns `Error::Unsupported`.

The unix backend type-checks for every target above but has only run in CI: `tests/install.rs` hooks a hand-written
function on Linux x86-64, and `tests/install_aarch64.rs` one on the Apple silicon macOS runner.
