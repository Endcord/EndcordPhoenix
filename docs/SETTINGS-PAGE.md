# Endcord inside Discord's settings

Status, 2026-12-08. Built against Phoenix build `407236a9-1e8a2000-1e866d4d` (the installed `Discord.exe`, 512 MB,
version 0.1.0.2383) by **reading its code**, then run by the user in a live Discord: the sidebar rows, switch rows,
cards, dividers and buttons have been seen working. The padding, the plugin grid, colours, filters and the group above
Billing are newer and wait for the next run; they are listed in the [live-test checklist](#live-test-checklist) at the
end.

Endcord has no window of its own: these pages are where its settings are.

| Piece | Where | State |
|---|---|---|
| "Endcord Settings" group in the sidebar with four tabs (Endcord, Plugins, Custom Profile while CustomProfile is on, Updater), with Discord's own icons | `crates/loader/src/settings.rs` | **On by default.** Seen live. Mapped by shape, which reproduces the hand-measured addresses exactly. `ENDCORD_SIDEBAR=0` turns it off |
| The pages, drawn inside Discord with Discord's own components | `crates/loader/src/native_page.rs`, `native_map.rs`, `common::page` | **On by default** on the measured build. `ENDCORD_NATIVE_PAGE=0` turns it off. Seen live |
| Fallback: a click opens Endcord's folder in Explorer | `settings.rs` | On a build the page's builders weren't measured on |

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

1. Copies the table near the image with one more group: heading "Endcord Settings", and our ids just above Discord's highest (0x20–0x22 on this build). Where it goes is the config's `settings_location`, picked on the Endcord page: **Top**, **Above Billing** (the default; the group listing Nitro 0x19 or Billing 0x1d), **Above Experience** (Appearance 0x0a, Accessibility 0x0c), **Above Games & Apps** (Registered Games 0x13, Connected Apps 0x12) or **Bottom** (before the unheaded group with Developer 0x10 and Log Out 0x18); last if the group isn't found. On this build the groups are: General (heading hidden), Billing, Experience, Games & Apps, Staff Only, Other (heading hidden). Picking another place rewrites the copy on Discord's UI thread between frames, so the group moves without a restart.
2. Raises the loop bound by one group and repoints the table loads at the copy.
3. Hooks four functions:
   - the per-id filter, which then lists our ids;
   - the label lookup, which answers our ids with our labels;
   - the section view;
   - the load path.
4. Gives each row an icon through a relocated copy of the icon-flag table. A flag is an icon's number in Discord's icon set, which is the icon names in alphabetical order (a table of name pointers next to the names: AngleBrackets is 7, Link 0x177, Keyboard 0x170, as the measured flags of Developer, Connected Apps and System say). When those three flags still read so, the rows get AngleBrackets (Endcord), PuzzlePiece 0x1fa (Plugins), Pencil 0x1e5 (Custom Profile) and Download 0xa6 (Updater) (every section's flag names its own icon this way: Account → User, Billing → CreditCard, Registered Games → GameController); otherwise they borrow Developer's, Connected Apps' and Registered Games' icons.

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

### Layout

A page from [`common::page`](../crates/common/src/page.rs) is drawn the way Discord draws its own settings, as a column 24 px apart. Every card has 16 px of padding set in its own style; text columns are `flex_1().min_w_0()`, so long text wraps instead of pushing a button out of its card.

1. **A header card**: the title (`heading-xl/semibold`), a dimmed line and a red line when something is wrong on the left, the page's buttons on the right; then count buttons (Plugins: the one in use primary), wrapping.
2. **Blocks**, each a small title (`heading-xs/semibold`) and 8 px under it:
   - a **section**: a card of items, 12 px apart with Discord's divider between each two. An item is Discord's settings switch row, a **button row** (label `body-md/medium` and dimmed description on the left, a secondary button on the right), a **drop-down row** (label on the left, a 285 px drop-down on the right, its list under it while open), a **pick-one row** (label and description over a row of buttons, the one picked primary) or a dimmed **note**;
   - a **search**: on the page itself, not in a card, as Endcord's plugin search lies: the search box across the page, then drop-downs side by side, each an equal share, a drop-down's list under its own field while open;
   - a **grid**: cards side by side in rows 12 px apart, each `flex_1().min_w_0()` so they are the same width, a short last row filled with empty space. A **plugin card** is a row of its name (`body-md/semibold`) and tags, a settings gear and its bare switch, then its dimmed description. A tag is a pill: `body-xs/semibold` in the tag's colour on a 16% wash of it, 4 px corners (background `{0u64, hsla}` at +0x150, corners at +0x130). The gear is the Settings icon in a Clickable. A **stat card** is a dimmed label, a value (`heading-lg/semibold`) and a line;
   - **actions**: a card of secondary buttons that wrap.

Colours are set on a Text's own style: dimmed is opacity 0.7, and green, red and brand are Discord's `#23a55a`, `#f23f43` and `#949cf7` as the text refinement's colour.

The page is rebuilt from the files at most every 1.5 s, and holds up to 256 switches and buttons. If it can't be built at that moment, Discord's own empty section 0 draws.

### The builders

All measured on this build (`native_map.rs`); each is checked against the exception table before use.

| Builder | Call |
|---|---|
| `div` | `0x78cc990(out[0x88], &Location)` |
| `flex` / `flex_col` | `0x78d3b90` / `0x78d3f30(out, self)` |
| `gap` | `0x5099290(out, self, px in xmm2)` |
| push child | `0x78b6c20(&mut Div, &AnyElement)` |
| Div into element | `0x78d40f0(out[0x20], &Div)` |
| a Div's style | `0x78cf330(&Div) -> &mut StyleRefinement` |
| SharedString | `0x703515d(out[0x18], ptr, len)` |
| Text | `0x50fae30(out[0x310], variant, &SharedString, &Location)` |
| Text into element | `0x5170650(out, &Text)` |
| Switch | `0x4a494ff(out[0x258], id ptr, id len, checked)` |
| `.label` / `.description` | `0x9d692` / `0x9d5c0(out, self, &SharedString)` |
| Switch into element | `0x4fbf130(out, &Switch)` |
| Card | `0x4fa0c50(out[0x2a0])` |
| Card push child | `0xe4d5cd(&mut Card, &AnyElement)` |
| Card into element | `0x4fc0690(out, &Card)` |
| Divider | `0x4fa1cb0(out[0x290])`, into element `0x4fc16e0(out, &Divider)` |
| Button | `0x2fae9ae(out[0x288], id ptr, id len, &SharedString)` |
| Button inner step | `0x7a28870(out[0x228], &Button)`, copied back over the Button |
| Button into element | `0x4fbe9e0(out, &Button)` |
| Clickable | `0x7e6e9b5(out[0x290], id ptr, id len, &SharedString)`; children go in its Div at `+0x188`, its click callback is at `+0x220` |
| Clickable into element | `0x7941e50(out, &Clickable)` |
| Deferred into element | `0x51ca910(out, &Deferred)`; a Deferred is `{child: AnyElement, priority: u64}` and is drawn after everything else |
| a Div's interactivity | `0x78cf370(&Div)`; `+0x4df` is the hitbox behaviour, 1 BlockMouse (Discord's floating layers set it) |
| Icon into element | `0x73c8980(out, &Icon)`; an Icon is 0x40 bytes: `[0] = 2`, `+0x20` size 3, `+0x28` a theme colour word, `+0x38` the icon's number, `+0x3b = 1` |
| theme | `0x790c520(&App)`; its colours at `+0x18` (`+0x40` or `+0x10` by the tag at `+0x10`); icons use the word at `+0x6a4` |
| redraw | `App::notify` `0x798a040(&mut App, entity index, version)` |

How the new ones were found:

- **Into element.** Each `mana_html::hosted` component has one "into element" function that loads its type name (`mana_html::hosted::Button`, `…::display::Card`, `…::display::Divider`) next to its size. The Switch's is the one already in use, which confirms the pattern.
- **Card.** Discord's community-overview settings page calls `Card::new`, sets `+0x299 = 1` and a flex column in the card's own `StyleRefinement` (its first field), pushes children through `0xe4d5cd` (`add rcx,280h`: the children `Vec`), and turns it into an element. The Card's render reads `+0x299` to add the theme's padding, and `+0x298`/`+0x29a` for its look and size.
- **Button.** The login screens build one with a per-crate copy of `Button::new` (identical code at `0x2fae9ae` and `0x2ff7e2f`), run `0x7a28870` on its inner element, and set the click callback at `+0x270`. The multi-step modal's "secondary" button sets `+0x222 = 1`; its "next" button leaves it 0.
- **Style fields.** `StyleRefinement`'s `Debug` impl names each field next to the offset it reads: the text refinement +0 (its `color` +0x88), `flex_grow` +0xf0, `flex_shrink` +0xf8, `opacity` +0x100, `padding` +0x198, `gap` +0x1b8, `min_size` +0x1f8, `flex_basis` +0x238, `flex_wrap` +0x276, `display` +0x277, `flex_direction` +0x278, `align_items` +0x279. The values follow taffy's enums (`Display::Flex` = 1, `FlexDirection::Column` = 1, `AlignItems::Center` = 4, `FlexWrap::Wrap` = 1), which the setters and the code's own writes confirm. An `Option<f32>` is `{tag u32, f32}`; a length is `{tag u32, f32}` with tag 0 pixels and 2 a fraction, so `flex_1`'s basis is the word 2 and `min_w_0` the word 0 (both seen in Discord's own setters); an `Option<Hsla>` is `{1u32, h, s, l, a}`.
- **Text styles.** The variant indexes the typography table, whose names and sizes are stored in order: 1 `heading-xs/semibold` 14 px, 7 `heading-lg/semibold` 20 px, 9 `heading-xl/semibold` 24 px, 14 `body-xs/semibold` 12 px, 15 `body-sm/normal` 14 px, 16 `body-sm/medium`, 19 `body-md/medium` 16 px. A Text's own `StyleRefinement` is at `+0x10`.
- **Card padding.** Setting `+0x299` does not pad a card (seen live), so the padding is written into the card's style.

### Callbacks

A Switch's change callback is an `Rc<dyn Fn>` at `+0x240`/`+0x248`, a Button's click callback one at `+0x270`/`+0x278`. Ours work like this:

- **The box.** It is a leaked `{strong: 1<<48, weak, control}` that is never freed. Switches and buttons are numbered in the order they are drawn, which is the order `Page::controls` lists them.
- **The vtable.** It is `[null, 8, 8, f, f, f]`, one for switches and one for buttons.
- **The call.** Discord calls a switch's `f(rcx = &control, dl = new value, r8 = Window, r9 = App)`, and a button's `f(rcx = &control, rdx = &ClickEvent, r8 = Window, r9 = App)`.
- **What `f` does.** It carries out the control through `common::page::act`, which writes `config.json` or `settings\<id>.json`, the files the loader watches. Then `f` calls `App::notify` with the settings view's entity, read from the view's `Context` while drawing, so the view redraws.
- **Buttons.**
  - An open opens a folder or file in Explorer, or an address in the browser.
  - **Relaunch Discord** starts the `endcord-launch.exe` next to the DLL with `--restart --exe <this Discord> --home <home>` (and `--plain` for safe mode). It runs out of Discord's process group, with no window, breaking away from Discord's job when that is allowed, so it outlives the Discord it closes.

### What each page holds

| Page | Header | Blocks |
|---|---|---|
| **Endcord** | version; a red line only when `status.json` reports a problem; **Relaunch Discord** | **General**: Start with Windows, Start minimized, "Where to put the Endcord settings section" (a drop-down of Endcord's choices: At the very top / Above the Nitro section / Below the Nitro section / Above Activity Settings / Below Activity Settings / At the very bottom), Endcord folder, Plugins folder. **Developer**: Debug logging, Crash probe, Log, Reload plugins, Clear cache. **Troubleshooting**: Safe mode. **About**: Source code |
| **Plugins** | counts Enabled / Disabled / New (when any) / Total: a count picks which plugins show, picked again all show | **search**: "Search plugins and their settings...", then the drop-downs "Show All" (Show All / Enabled / Disabled / New / UserPlugins when there are some, following the counts) and "Filter by Tags" (several tags at once; a plugin needs every one). Then a card per plugin they list, two to a row, popular first, then by name (turning one on doesn't move it): its name and tags (blue POPULAR, green NEW), a settings gear and its switch, its description. The gear opens a small panel over the cards, in the card's row and just under its title line, with the plugin's name, a close cross, and a switch per on/off setting, a row of buttons per pick-one setting, a note naming `settings\<id>.json` for a number or text setting; the cards behind it are dimmed |
| **Custom Profile** | "Unsaved changes" in gold, "CustomProfile is off" in red, or Saved / On; **Save** and **Discard** while something is unsaved, CustomProfile's page buttons (**Share**, which saves first, **Join the Endcord server**) and **Reset** (puts the page's settings back, to be saved too) | A switch to turn CustomProfile on while it is off; then CustomProfile's settings marked `page: "profile"`, under their `section` titles in the order the plugin gives (`order`): on/off settings with a Discord icon (`icon`), pick-one settings as buttons (four choices or fewer), a drop-down, or a drop-down with a search (more than sixteen), text fields, and colour settings (a field with the colour and its `#rrggbb` that opens the colour picker, and a cross that clears it). While something is unsaved, a gold card with **Save** ends the page |
| **Updater** | version; the last check, coloured; **Check for Updates** (runs `endcord-launch --check-update`, which asks GitHub and downloads a newer release for the next start), **What's New** | **Updates**: Automatically update, Include pre-releases, a problem or a staged update |

The filter, the tags, the open drop-down, the open settings and the search are kept in the loader while Discord runs (`page::View`); the search empties when the page closes.

- **Drop-downs.** A field (a Clickable with the field look: darker than the page, 8 px corners, a 1 px border, blue while open) shows the picked choice, or a faint placeholder, and a chevron (ChevronSmallDown 0x75, ChevronSmallUp 0x78 while open). A click opens the list under it: the choices in a rounded box, the picked ones washed in the brand colour with CheckmarkSmall (0x6f). The list takes its place in the page and moves what is under it down, rather than lying over it: a Discord Card may clip what overflows it, and the drop-down in General sits in one. Picking a choice closes it; the tag filter stays open for more. Any other control closes it.

- **Search.** A plugin matches when every word typed is in its name, its initials ("ml" is Message Logger), its id, description or tags, or (from three letters on) one of its settings' descriptions. Case doesn't matter.
- **Hide Endcord.** The key hook goes on Discord's UI thread as soon as its window shows (put in from the watch thread: a thread of this process can be hooked from any of its threads). With the Hide Endcord plugin on, F8 alone takes the group out: the sidebar loop's bound is set back to Discord's own count, and the table copy holds Discord's groups only, so the list is exactly Discord's. F8 again, or turning the plugin off, puts the group back where the config says. Done on the UI thread, between messages, like moving the group.
- **Typing into it.** Discord's own text field needs an entity Endcord can't make yet (below), so the box is a Clickable that shows the query, a caret and a cross. A `WH_GETMESSAGE` hook on Discord's UI thread (put in once, see Hide Endcord) takes the keys while the box is clicked. While the box has the keys, the hook turns each key press into a key for the box and hands Discord `WM_NULL` instead: characters come through `TranslateMessage` as `WM_CHAR` (surrogate pairs joined), Backspace and Ctrl+Backspace delete, Ctrl+V pastes the clipboard's first line, Escape, Enter and Tab stop. Modifiers and Alt combinations pass, so Discord's idea of the held keys stays right and AltGr characters arrive. A mouse click anywhere stops it; a click on the box starts it again. The page is asked to redraw through `App::notify`, only while nobody holds the App: the App sits in a `RefCell` whose flag, just before it, was seen at -1 while drawing (the layout check), and reads 0 between Discord's handlers.
- **Restart required.** A plugin that declares `restartNeeded` (or a setting that does), turned on or off or changed while Discord runs, puts a card at the top of the Plugins and Custom Profile pages: a Warning icon, "Restart required" in gold, "Restart now to apply new plugins and their settings (names)", and **Restart** (Relaunch Discord).
- **Save.** The Custom Profile page holds its changes in `View::unsaved` until **Save** writes them to CustomProfile's settings file at once (a setting put back by Reset is left out of the file, and the loader then hands the plugin its default). The watch thread applies the file on its next tick, then hands the plugin `saved` (or the button that saved first, Share), so the plugin acts on what was saved. Typing into a field and pressing Save keeps what was typed.
- **Only while it is on.** The sidebar's per-id filter, already hooked to list Endcord's rows, answers no for the Custom Profile row while CustomProfile is off (the watch thread keeps that current every second, and the page's own switch at once).
- **Drop-downs with a search.** A pick-one setting with more than sixteen choices opens into a search field (a magnifier, what is typed, a caret) over the first 40 choices whose label has every word typed, then "N more. Type to narrow them down." Opening it sends keys to its search (the same key hook as the plugins' search box); a click elsewhere stops the typing and keeps the list open, Escape closes it, picking a choice closes it. Closed, the page carries only the picked label, so a list of 700 doesn't make 700 controls.
- **The colour picker.** A colour setting's field opens a panel laid out as a browser's colour picker:
  - a square of shades of one hue, drawn as two of gpui's linear gradients (white to the hue left to right, clear to black top to bottom over it), with 21 × 12 clear cells over them, each a colour to pick, a ring on the one nearest the colour set;
  - an eyedropper, the colour in a circle, and a bar of 36 hues, each a short gradient;
  - the colour's numbers as R G B, H S L or one hex field (a click types into one; ArrowsUpDown switches the three ways);
  - the 24 colours to pick.

  The gradients write gpui's `Background` into the style: tag 1 (linear gradient) at +0x150, colour space 0 (sRGB), the angle at +0x18 (CSS degrees), and two stops at +0x1c (an `Hsla`, then where it sits from 0 to 1). Those offsets are the ones the quad shader's own reflection gives (checked by `settings_map`'s real-build test). The eyedropper waits for the next left click on Discord's UI thread (the key hook sees it first): the click doesn't reach Discord, and the screen's pixel under it (`GetPixel` on the screen's DC) becomes the colour. Escape or a right click puts it away.
- **Icons by name.** A setting's `icon` names one of Discord's icons; `native_map::ICON_NAMES` gives each name's number on the measured build (checked against the icon-name table by `settings_map`'s real-build test).
- **More controls.** A page holds up to 1024 switches and buttons (256 before; with many plugins on and a long settings panel open, the panel was dropped to stay under the limit).
- **The settings panel.** The panel sits in its card's row with `position: absolute` under the title line, in a box that blocks clicks but lets the scroll wheel through (hitbox behaviour 2, BlockMouseExceptScroll, which Discord's own floating layers use): a panel taller than the window scrolls with the page under the mouse. Discord paints a div's children in the order they were added, so with a panel open the rows are added bottom row first into a `flex-direction: column-reverse` column: each row paints over the rows under it, and the panel over the cards below it. The column gets bottom padding as tall as the panel can be, so a panel opened low down isn't cut off. (The first version used gpui's `Deferred`; in the live Discord the cards dimmed but the panel never showed.)
- **Start with Windows.** A `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value, "Endcord Phoenix", runs `endcord-start.exe --home <home> --exe <this Discord> [--minimized]`. `endcord-start` has no window; it starts `endcord-launch` with the same arguments and no console. `--minimized` makes the launcher minimize Discord's window once it shows. The loader writes or removes the value when the switch changes, and again at every start so it follows the install.
- **Developer.** Debug logging writes each event handed to the plugins (its name, size and what came of it, never its contents) and each request decision to the log. Crash probe is `ENDCORD_CRASH_PROBE` as a setting, read at start. Clear cache deletes `cache\`, so the next start maps Discord again. **Reload plugins** sets a flag the watch thread reads on its next tick: it forgets every plugin, so the next sync loads each one again from its file and starts the ones that are on.

The loader uses the network once, for oneko's cat: its sprite sheet, from a pinned address, through Windows' `curl.exe`, kept in `cache\oneko.gif`. `endcord-launch` checks for updates.

**Only on the measured build.** These builders are monomorphised generics with no strings of their own, so unlike the sidebar they are not re-found by shape yet. On another build the page stays off and the rows open Endcord's folder. To re-measure, start from the anchors above and the ones noted in `native_map.rs`:

- the type-name strings inside each "into element" function;
- `div()` being the most-called 0x88-byte builder;
- Party Mode's page (`user\party_mode.rs`), which uses the same chain;
- the login screens and the multi-step modal for the Button, the community-overview page for Card and Divider.

## Live-test checklist

Run these in this order. Use `ENDCORD_CRASH_PROBE=1` for any step that could crash: it logs the faulting address to `%APPDATA%\EndcordPhoenix\logs\endcord.log`. Each step names what to look for in that log.

1. **Map and rows.**
   - Log: `settings: the in-Discord page is ready`.
   - Discord: User Settings shows "Endcord Settings" with three rows and icons, just above Billing (or where "Where to put the Endcord settings section" says).
   - Log: `settings: Endcord Settings group added at … as group 1`.
2. **Layout.**
   - Click "Endcord": a header card (title, version line, Relaunch Discord), then General, Developer, Troubleshooting and About. Every card has room inside; no text runs out of its card.
   - If it crashes, the probe names the builder: check it against the table above.
   - If the status line or the tags aren't coloured, the text refinement's colour is off; nothing else depends on it.
   - Click "Plugins": the counts in the header card; under it, on the page, the search box and the two drop-downs; then plugin cards two to a row, the same width, scrolling to the bottom.
   - Click "Account": the page closes and Account works as normal.
3. **Switches and buttons.**
   - Turn a plugin on: its card stays where it is, `config.json` says so within a second, and the log says the plugin started.
   - Press a count: the list follows and the count turns primary; "Show All" reads the same. Open "Filter by Tags", pick Privacy then Chat: only plugins with both show, the field reads "Privacy, Chat".
   - Click the search box: its border turns blue and a caret shows (log at start: `the key hook is in`). Type: the cards narrow with each key. Backspace, Escape, a click elsewhere. If keys only show after moving the mouse, the log says why (`the App's cell wasn't confirmed`).
   - Press a card's gear: a panel opens over the cards under it, the cards dim. A click on the panel never flips a card under it. Flip an on/off setting and pick another choice: `settings\<id>.json` follows, and the log shows no "not applied". The cross or the gear closes it.
   - Endcord page: open "Where to put the Endcord settings section" and pick another place: the list closes and the group moves. Turn Start with Windows on: the log shows the command it runs; `endcord-start.exe` must be next to the loader.
   - Turn Hide Endcord on and press F8: the group goes (log: `Endcord hidden`); F8 again brings it back.
   - Turn oneko on: the panda walks after the pointer over Discord and sits by it; the cat and the puppy join from its settings (log: `the cat's sheet is in`).
   - "Reload Plugins": the log says `reloading every plugin`, then each plugin that is on starts again.
   - "Open Plugins Folder" opens the folder in Explorer. "GitHub" opens the browser.
   - "Relaunch Discord": Discord closes and comes back with Endcord within a few seconds. If it closes and stays closed, the launcher died with it: check the log for `relaunching Discord`.
   - "Restart Without Endcord" brings Discord back without the Endcord rows.
   - If a button draws but does nothing, the click callback's offset or signature is off.
4. **Fallback.** Start once with `ENDCORD_NATIVE_PAGE=0`. A row click (after the first 45 s) opens Endcord's folder, and Discord stays on the page it was on.
5. **Updater.**
   - Publish a test release with a higher version.
   - Start through an installed `endcord-launch`: it prints `downloading Endcord …` then `updated Endcord to …`.
   - Discord's Updater page shows "up to date".

## Rules

- Clean-room: no code from Sunbird or other Phoenix projects. Ideas from their documentation only.
- Every locator has a real-build test.
- A step that doesn't check out turns its feature off. It never guesses.
- Out of scope: build expiry, staff flags, and any change to Discord's access checks.

## Not done yet

- **Discord's own text field.** Discord's text field (`hosted::EditableText`, `SearchBar`, `TextInput`) is bound to a model entity its caller owns (EditableText reads an `Entity<…>` at `+0x228` and checks its TypeId against the constant at `0x130200b0`, used in 398 places), so using it needs Endcord to create that entity inside Discord through the model's own `App::new` instantiation. `0x7d2e4a0` makes an `EditableTextState` from a boxed builder, and keyed state lives in `0xa1bb110`; the model type itself is still to be named. The search box takes its keys through a message hook until then: no text selection or caret movement.
- **A real modal.** Discord's modals are views pushed onto its modal stack, which needs the same entity creation. Plugin settings use the panel above until then.
