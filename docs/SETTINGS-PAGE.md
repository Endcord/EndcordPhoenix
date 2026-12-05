# Endcord inside Discord's settings

Status, 2026-12-05. Built against Phoenix build `407236a9-1e8a2000-1e866d4d` (the installed `Discord.exe`, 512 MB)
by **reading its code**. Phoenix is not open to the public yet, so only the sidebar rows have been seen in a live
Discord. Everything else is behind a check, falls back to something safe, and is listed in the
[live-test checklist](#live-test-checklist) at the end.

Endcord has no window of its own: these pages are where its settings are.

| Piece | Where | State |
|---|---|---|
| "Endcord Settings" group in the sidebar with Endcord's own tabs (Endcord, Plugins, Themes, Updater, Backup & Restore, Diagnostics), with Discord's own icons | `crates/loader/src/settings.rs` | **On by default.** The first four rows were seen live earlier (hand-measured version). Now mapped by shape, which reproduces the hand-measured addresses exactly. `ENDCORD_SIDEBAR=0` turns it off |
| The pages, drawn inside Discord with Discord's own components | `crates/loader/src/native_page.rs`, `native_map.rs`, `common::page` | **On by default** on the measured build. `ENDCORD_NATIVE_PAGE=0` turns it off. Not run live yet |
| Fallback: a click opens Endcord's folder in Explorer | `settings.rs` | On a build the page's builders weren't measured on |
| Themes painted into Discord itself | `crates/loader/src/theme.rs`, `theme_locate.rs`, `common::theme_patch` | **On when a theme is chosen.** Tested against the real theme file in the build; not run live yet |

None of this touches Discord's access checks.

## The sidebar rows

The sidebar reads its sections from a table of groups, each 0x40 bytes:

| Offset | Field |
|---|---|
| +0x00 | discriminant (0 = visible heading) |
| +0x08 / +0x10 | i18n heading key |
| +0x18 / +0x20 | resolved heading text |
| +0x28 | hash |
| +0x30 / +0x38 | the group's section-id run |

The walk loops while its byte offset is below `groups × 0x40` and loads the table with `lea`s.

### What the loader does

1. Copies the table near the image and adds one more group: heading "Endcord Settings", and our ids just above Discord's highest (0x20–0x25 on this build).
2. Raises the loop bound by one group and repoints the table loads at the copy.
3. Hooks four functions:
   - the per-id filter, which then lists our ids;
   - the label lookup, which answers our ids with our labels;
   - the section view;
   - the load path.
4. Gives each row an icon by copying a real section's flag into a relocated copy of the icon-flag table: Developer (Endcord), Connected Apps (Plugins), Appearance (Themes), Registered Games (Updater), Data & Privacy (Backup & Restore), System (Diagnostics).

### Mapped by shape, not by address

[`settings_map.rs`](../crates/loader/src/settings_map.rs) derives every address from the build. The result is cached per build in `cache\settings-<fingerprint>.json`, and checked again before use.

Three functions come from [`manifests/phoenix-settings.json`](../manifests/phoenix-settings.json): the sidebar host, the label lookup and the section view. The rest follow from them:

| Piece | How it is found |
|---|---|
| group table and loop bound | `cmp reg, N×0x40` in the sidebar, then the first `lea [rip+…]` after it; every `lea` of the same table is a site to repoint |
| icon flags | a `lea rcx,[rip+…]` followed by a word load from `[rcx+reg*2]` |
| per-id filter | the one function under 0x100 bytes that reads a byte through `rdx` and tail-jumps to the function after the label lookup |
| load path and section offset | small functions in `host\load.rs`'s callers that do `mov [rcx+off], dl` and then call one `load.rs` function. Two must agree, and the section view must read the same offset |
| selection call | `mov cl,[reg+off]` then a `call` to a function under 0x40 bytes |
| content header | the other `sidebar.rs` function that reads the offset and calls the label lookup |

The real-build tests pin all of them to the values measured by hand. Run them with:

```powershell
cargo test --release -p endcord-loader --test settings_map -- --ignored --nocapture
```

Point them at another build with `ENDCORD_PHOENIX_EXE`: then deriving at all is the check, and `--nocapture` prints the new map.

### The click

A click stores the row's id as the selected section and calls the load path. The load-path hook takes over from there, so no Discord code ever sees an id it doesn't know:

- **The page can be drawn:** section 0 is selected instead and our page opens over it (below).
- **It can't (another build, or `ENDCORD_NATIVE_PAGE=0`):** the section that was showing is put back **before** Discord's load runs, and Endcord's folder opens in Explorer. That folder holds `config.json` and every settings file.
  - The folder opens at most once per 800 ms.
  - It never opens in the first 45 s after start-up, when Discord restores its selected section.

The section-view hook is a safety net: should our id ever be the selected section, it draws the one that was showing.

## The pages

### Opening and closing

A click selects **section 0**. Section 0 is a real section: the section view draws an empty `div()` for it, and the load path has a case for it. No sidebar row uses it, so a click on any real row afterwards is always a change.

Three other things happen while our page is open:

- **Highlight.** The sidebar's selection call (`0x2829b9` → `0x830010f`, which maps sections 4–7 to Account) is redirected through a stub near the image. It returns our row's id, so our row is the highlighted one.
- **Header.** The label lookup answers section 0 with our title.
- **Closing.** Any real section loaded or drawn closes our page.

### Drawing

While the page is open, the section view builds a column and writes it to its output (a 0x20-byte `AnyElement`):

1. `div → flex → flex_col → gap(16px)`.
2. A heading (`Text` variant 7).
3. The page's blocks from [`common::page`](../crates/common/src/page.rs), in order:
   - a section title, as body text in capitals (only two text styles are measured);
   - a line of text (`Text` variant 0x12);
   - or a `mana_html::hosted::Switch` row: label, description, switch.

The page is rebuilt from the files at most every 1.5 s, and holds up to 256 switch rows. If it can't be built at that moment, Discord's own empty section 0 draws.

The builders, measured on this build (`native_map.rs`, each checked against the exception table or its bytes):

| Builder | Call |
|---|---|
| `div` | `0x78cc990(out[0x88], &Location)` |
| `flex` / `flex_col` | `0x78d3b90` / `0x78d3f30(out, self)` |
| `gap` | `0x5099290(out, self, px in xmm2)` |
| push child | `0x78b6c20(&mut Div, &AnyElement)` |
| Div into element | `0x78d40f0(out[0x20], &Div)` |
| SharedString | `0x703515d(out[0x18], ptr, len)` |
| Text | `0x50fae30(out[0x310], variant, &SharedString, &Location)` |
| Text into element | `0x5170650(out, &Text)` |
| Switch | `0x4a494ff(out[0x258], id ptr, id len, checked)` |
| `.label` / `.description` | `0x9d692` / `0x9d5c0(out, self, &SharedString)` |
| Switch into element | `0x4fbf130(out, &Switch)` |
| redraw | `App::notify` `0x798a040(&mut App, entity index, version)` |

### Switch callbacks

A Switch's change callback is an `Rc<dyn Fn>` at `+0x240`/`+0x248`. Ours works like this:

- **The box.** It is a leaked `{strong: 1<<48, weak, row}` that is never freed.
- **The vtable.** It is `[null, 8, 8, f, f, f]`.
- **The call.** Discord calls `f(rcx = &row, dl = new value, r8 = Window, r9 = App)`.
- **What `f` does.** It carries out the row through `common::page::act`, which writes `config.json`, `settings\<id>.json` or a backup, the files the loader watches. Then `f` calls `App::notify` with the settings view's entity, read from the view's `Context` while drawing, so the view redraws.
- **Buttons.** A button is a switch that is always drawn off. Switching it on runs it once, on its own thread:
  - an open opens a folder or file in Explorer, or an address in the browser;
  - **Relaunch Discord** starts the `endcord-launch.exe` next to the DLL with `--restart --exe <this Discord> --home <home>` (and `--plain` for safe mode). It runs out of Discord's process group, with no window, breaking away from Discord's job when that is allowed, so it outlives the Discord it closes.

### What each page holds

The pages follow Endcord's own settings tabs (`src/components/settings/tabs` in Endcord): the same sections, titles and wording, kept to what the native client can do. Phoenix has no CSS, so QuickCSS, Custom CSS and the Appearance and Window switches have no counterpart; there is no text input yet, so search, filters and the language picker are left out.

| Page | Contents |
|---|---|
| **Endcord Settings** | version and plugins on; **Support Endcord** (Star on GitHub); **Quick Actions**: Notification Log (the log file), Relaunch Discord, Open Settings Folder, View Source Code |
| **Plugins** | Enabled / Disabled / New / Total; under **Plugins**, a switch per plugin, popular first, with New and Popular badges. Under a plugin that is on, its settings: a switch per on/off setting, a switch per choice of a pick-one setting, and a line for each number or text setting naming the `settings\<id>.json` it is set in. Under **Your Plugins**, **Open Plugins Folder** |
| **Themes** | **Local Themes**: Discord's own colours or one theme, as a choice of one; **Open Themes Folder**; **Relaunch Discord**, since a theme is painted as Discord starts |
| **Endcord Updater** | **Automatically update**, **Include pre-releases**; **Repo**; **Updates**: version, the last check, a staged update, **What's New** (the releases page). The loader never uses the network: `endcord-launch` does the checking |
| **Backup & Restore** | **Export Settings** writes `backups\endcord-settings <date>.json` (plugins on, their settings, theme, update options) and opens the folder; **Import Settings** lists the newest ten backups, and importing one exports the current settings first |
| **Diagnostics** | from `status.json`: loader version, Discord build, state and scan time; **Plugin health**; **Hooks**; **Gateway** counts; **Safe mode**: Restart in safe mode (Discord without Endcord), Open the Log |

**Only on the measured build.** These builders are monomorphised generics with no strings of their own, so unlike the sidebar they are not re-found by shape yet. On another build the page stays off and the rows open Endcord's folder. To re-measure, start from the anchors noted in `native_map.rs`:

- the type-name strings inside each "into element" function (`mana_html::hosted::Switch`, `mana_gpui::components::text::Text`);
- `div()` being the most-called 0x88-byte builder;
- Party Mode's page (`user\party_mode.rs`), which uses the same chain.

## Themes in Discord

Phoenix's four built-in themes (`dark` "Ash", `light`, `midnight` "Onyx", `darker` "Dark") are **one JSON text in read-only data**: 749 colour tokens each, every value `"#rrggbbaa"`. It is parsed once, lazily, on first use.

The initialiser is the one function that names the panic message "built-in theme file parses", and it passes the text as `lea rdx,[rip+text]; mov r8d,len`. [`theme_locate.rs`](../crates/loader/src/theme_locate.rs) finds it that way. The result is cached in `cache\theme-<fingerprint>.json` and re-read before trust.

[`theme_patch.rs`](../crates/common/src/theme_patch.rs) plans the rewrite:

- **Every slot is filled.** All four slots get the theme's base theme's colours, then the theme's own, so the theme shows whichever appearance is picked in Discord.
- **Friendly tokens.** Endcord's classic names (`background-primary`, `brand`, …) each stand for a few of Discord's Mana tokens. Tokens that share the anchor's colour in the base theme follow it, unless that colour is shared by more than 30 tokens. `brand` also carries darker hover and active shades.
- **Discord's own names** (`text-default`, `background-base-lower`, …) are set exactly. Unknown names are reported and skipped.
- **Untouched:** `shadows` and `high_contrast`.

The loader checks that the patched text still scans as the same file, then writes the hex digits in place with `VirtualProtect`. Lengths never change, so nothing is repointed. This happens in init, before Discord's main thread runs, so a new choice on the Themes page shows after Discord restarts (the page says so). The real-build test plans every built-in theme against the real file with nothing skipped.

## Live-test checklist

Run these when Phoenix can be run, in this order. Use `ENDCORD_CRASH_PROBE=1` for any step that could crash: it logs the faulting address to `%APPDATA%\EndcordNative\logs\endcord.log`. Each step names what to look for in that log.

1. **Map and rows.**
   - Log: `settings: mapped the sidebar … (load 0x…, section byte +0x…)` on the first start, nothing on the second (cached).
   - Log: `settings: the in-Discord page is ready`.
   - Discord: User Settings shows "Endcord Settings" with four rows and icons.
2. **Pages.**
   - Click "Plugins": our row highlights, the header reads "Plugins", and the column of switches draws.
   - Scroll to the bottom: the whole list is reachable. If the view doesn't scroll, the plugin list needs splitting into pages.
   - Click "Account": the page closes and Account works as normal.
   - If the page draws empty, the build step returned early (see the log). If it crashes, the probe names the builder; check its signature against the table above.
3. **Switches and buttons.**
   - Turn a plugin on: the switch redraws on, `config.json` says so within a second, and the log says the plugin started.
   - Its settings appear under it. Flip an on/off setting and pick another choice: `settings\<id>.json` follows, and the log shows no "not applied".
   - "Open Plugins Folder" opens the folder in Explorer, and the switch flips back. "View Source Code" opens the browser.
   - "Relaunch Discord": Discord closes and comes back with Endcord within a few seconds. If it closes and stays closed, the launcher died with it: check the log for `relaunching Discord`.
   - Backup & Restore: Export, change a switch, Import the backup; the switch comes back.
   - Diagnostics lists the hooks as on; "Restart in safe mode" brings Discord back without the Endcord rows.
4. **Theme.**
   - Pick Nord on the Themes page and restart Discord.
   - Log: `theme "Nord": … tokens set, … values written`.
   - Discord is Nord in every appearance. Pick "Discord's own colours" and restart: back to normal.
   - If a colour looks wrong, change the anchor lists in `theme_patch::FRIENDLY`.
5. **Fallback.** Start once with `ENDCORD_NATIVE_PAGE=0`. A row click (after the first 45 s) opens Endcord's folder, and Discord stays on the page it was on.
6. **Updater.**
   - Publish a test release with a higher version.
   - Start through an installed `endcord-launch`: it prints `downloading Endcord …` then `updated Endcord to …`.
   - Discord's Updater page shows "Up to date".

## Rules

- Clean-room: no code from Sunbird or other Phoenix projects. Ideas from their documentation only.
- Every locator has a real-build test.
- A step that doesn't check out turns its feature off. It never guesses.
- Out of scope: build expiry, staff flags, and any change to Discord's access checks.
