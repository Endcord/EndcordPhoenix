# Endcord inside Discord's settings

Endcord has no window of its own. Its settings are pages inside Discord's User Settings, drawn by the loader with
Discord's own components.

As of 2026-12-08 this is built against Phoenix build `407236a9-1e8a2000-1e866d4d` (the installed `Discord.exe`, 512 MB,
version 0.1.0.2383) by reading its code, then run by the user in a live Discord. The sidebar rows, switch rows, cards,
dividers, buttons and the plugin grid have been seen working. Newer pieces wait for the next run and are in the
[live-test checklist](#live-test-checklist).

| Piece | Where | State |
|---|---|---|
| "Endcord Settings" group in the sidebar: Endcord, Plugins, Custom Profile (while CustomProfile is on) and Updater, with Discord's own icons | `crates/loader/src/settings.rs` | On by default, seen live. Mapped by shape, which reproduces the hand-measured addresses exactly. `ENDCORD_SIDEBAR=0` turns it off |
| The pages, drawn with Discord's own components | `crates/loader/src/native_page.rs`, `native_map.rs`, `shape.rs`, `common::page` | On by default on any build whose builders are unchanged, seen live on the measured one. `ENDCORD_NATIVE_PAGE=0` turns it off |
| Fallback: a click opens Endcord's folder in Explorer | `settings.rs` | On a build the page builders weren't measured on |

None of this touches Discord's access checks.

## Checking a new build

Run `endcord-check --full /path/to/discord-phoenix` against the exact executable you intend to launch.
`--full` also verifies the native Message Logger menu, its local event receivers and deleted-text color on Linux x86-64.
Add `--json` for machine-readable results. A failed check exits with status 1.

Measured Linux Stable, PTB and Canary builds are listed in `native_map/linux_builds.rs`. Both the offline checker and loader verify
the measured builder bodies before use. After a successful scan, open Endcord and Plugins in a live
client and exercise a switch, a dropdown and the plugin settings modal.

For repeatable UI checks, see the [live test instructions](../tools/phoenix-compat/live/README.md).
The native page module delegates the GPUI ABI and buffers to `native_page/builders.rs`, modal and
dropdown rendering to `native_page/overlays.rs`, style writes to `native_page/paint.rs`, input to `native_page/input.rs` and rendering to `native_page/render.rs`.
Linux compatibility checks also run the Message Logger resolver without its recorded addresses.
A relocated menu must match the measured body, its helper call targets and both receivers.
Ambiguous candidates keep the affected feature disabled.

## The sidebar rows

The sidebar reads its sections from a table of groups, each 0x40 bytes:

| Offset | Field |
|---|---|
| +0x00 | discriminant (0 = visible heading) |
| +0x08 / +0x10 | i18n heading key |
| +0x18 / +0x20 | resolved heading text |
| +0x28 | hash |
| +0x30 / +0x38 | the group's section-id run |

The walk loops while its byte offset is below `groups × 0x40`, and loads the table with `lea`s.

### What the loader does

1. Copies the table near the image with one more group, headed "Endcord Settings". Its ids start at 0x20 unless
   Discord already uses ids that high, in which case they start just above Discord's highest (0x20 to 0x23 on this
   build).
2. Raises the loop bound by one group and repoints the table loads at the copy.
3. Hooks four functions:
   - the per-id filter, which then lists Endcord's ids
   - the label lookup, which answers them with Endcord's labels
   - the section view
   - the load path
4. Gives each row an icon through a relocated copy of the icon-flag table (see below).

Where the group goes is the config's `settings_location`, picked on the Endcord page under "Position in the settings
sidebar":

| Choice | Goes |
|---|---|
| At the very top | before every group |
| Above the Nitro section (default) | before the group listing Nitro 0x19 or Billing 0x1d |
| Below the Nitro section | after that group |
| Above Activity Settings | before the group listing Registered Games 0x13 or Connected Apps 0x12, Phoenix's Games & Apps |
| Below Activity Settings | after that group |
| At the very bottom | before the unheaded group with Developer 0x10 and Log Out 0x18 |

On Phoenix, "Below Activity Settings" and "At the very bottom" land in the same place, since nothing sits between them.
A group that isn't found puts Endcord's last. On this build the groups are General (heading hidden), Billing,
Experience, Games & Apps, Staff Only, and Other (heading hidden). Picking another place rewrites the copy on Discord's
UI thread between frames, so the group moves without a restart.

Icons: a flag is an icon's number in Discord's icon set, and the set is the icon names in alphabetical order (a table of
name pointers next to the names). AngleBrackets is 7, Link 0x177 and Keyboard 0x170, as the measured flags of
Developer, Connected Apps and System say. Every section's flag names its own icon this way: Account is User, Billing is
CreditCard, Registered Games is GameController. When those three flags still read so, the rows get AngleBrackets
(Endcord), PuzzlePiece 0x1fa (Plugins), Pencil 0x1e5 (Custom Profile) and Download 0xa6 (Updater). Otherwise they
borrow the icons of Developer, Connected Apps and Registered Games.

### Mapped by shape, not by address

[`settings_map.rs`](../crates/loader/src/settings_map.rs) derives every address from the build. The result is cached
per build in `cache\settings-<fingerprint>.json` and checked again before use.

Three functions come from [`manifests/phoenix-settings.json`](../manifests/phoenix-settings.json): the sidebar host,
the label lookup and the section view. The rest follow from them:

| Piece | How it is found |
|---|---|
| group table and loop bound | `cmp reg, N×0x40` in the sidebar, then the first `lea [rip+…]` after it. Every `lea` of the same table is a site to repoint |
| icon flags | a `lea rcx,[rip+…]` followed by a word load from `[rcx+reg*2]` |
| per-id filter | the one function under 0x100 bytes that reads a byte through `rdx` and tail-jumps to the function after the label lookup |
| load path and section offset | small functions among `host\load.rs`'s callers that do `mov [rcx+off], dl` and then call one `load.rs` function. Two must agree, and the section view must read the same offset |
| selection call | `mov cl,[reg+off]` then a `call` to a function under 0x40 bytes |
| content header | the other `sidebar.rs` function that reads the offset and calls the label lookup |

The real-build tests pin all of them to the values measured by hand:

```powershell
cargo test --release -p endcord-loader --test settings_map -- --ignored --nocapture
```

Point them at another build with `ENDCORD_PHOENIX_EXE`. Then deriving at all is the check, and `--nocapture` prints
the new map.

### The click

A click stores the row's id as the selected section and calls the load path. The load-path hook takes over from there,
so no Discord code ever sees an id it doesn't know.

- If the page can be drawn, section 0 is selected instead and Endcord's page opens over it (below).
- If it can't (another build, or `ENDCORD_NATIVE_PAGE=0`), the section that was showing is put back before Discord's
  load runs, and Endcord's folder opens in Explorer. That folder holds `config.json` and every settings file. It opens
  at most once per 800 ms, and never in the first 45 s after start-up, when Discord restores its selected section.

The section-view hook is a safety net. Should an Endcord id ever be the selected section, it draws the one that was
showing.

## The pages

### Opening and closing

A click selects section 0. Section 0 is a real section: the section view draws an empty `div()` for it, and the load
path has a case for it. No sidebar row uses it, so a click on any real row afterwards is always a change.

While an Endcord page is open:

- The sidebar's selection call (`0x2829b9` → `0x830010f`, which maps sections 4 to 7 to Account) is redirected through
  a stub near the image that returns the Endcord row's id, so that row is highlighted.
- The label lookup answers section 0 with the page's title, for the header.
- Any real section loaded or drawn closes the page.

### Layout

A page from [`common::page`](../crates/common/src/page.rs) is drawn the way Discord draws its own settings, as a column
with 24 px between blocks. Every card has 16 px of padding set in its own style. Text columns are
`flex_1().min_w_0()`, so long text wraps instead of pushing a button out of its card.

1. A header card. On the left, the title (`heading-xl/semibold`), a dimmed line, and a status line in its colour (red
   when something is wrong). One or two buttons sit to the right of the title. With three or more, the buttons go on
   their own line under the title, so a long row of them doesn't crush it. Then the count buttons (Plugins, the one in
   use primary), wrapping.
2. Blocks, each with a small title (`heading-xs/semibold`) 8 px above it:
   - A section: a card of items 12 px apart, with Discord's divider between each two. An item is one of:
     - Discord's settings switch row
     - a button row: label (`body-md/medium`) and dimmed description on the left, a secondary button on the right
     - a drop-down row: label on the left, a 285 px drop-down on the right, its list under it while open
     - a pick-one row: label and description over a row of buttons, the picked one primary
     - a text field: label and description over a field that shows what it holds, or a faint placeholder
     - a colour field
     - a dimmed note
   - A search, on the page itself rather than in a card, laid out like Endcord's plugin search. The search box spans
     the page, then drop-downs sit side by side, each an equal share, with a drop-down's list under its own field while
     open.
   - A grid: cards side by side in rows 12 px apart, each `flex_1().min_w_0()` so they're the same width, with a short
     last row filled out with empty space. A plugin card is a row with its name (`body-md/semibold`), its tags, a
     settings gear and its bare switch, then its dimmed description. A tag is a pill: `body-xs/semibold` in the tag's
     colour on a 16% wash of it, with 4 px corners (background `{0u64, hsla}` at +0x150, corners at +0x130). The gear is
     the Settings icon in a Clickable. A stat card is a dimmed label, a value (`heading-lg/semibold`) and a line.
   - Actions: a card of secondary buttons that wrap.

Colours are set on a Text's own style. Dimmed is opacity 0.7. Green, red and brand are Discord's `#23a55a`, `#f23f43`
and `#949cf7`, set as the text refinement's colour.

The page is rebuilt from the files at most every 1.5 s. If it can't be built at that moment, Discord's own empty
section 0 draws. A page holds up to 1024 switches and buttons. The limit was 256, and with many plugins on and a long
settings panel open, the panel got dropped to stay under it.

### The builders

Measured on build `407236a9-1e8a2000-1e866d4d` (`native_map.rs`). On any build each is found by its code and used only
when its masked body hashes to what was measured (see Other builds below). The addresses here are the measured ones.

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
| Clickable | `0x7e6e9b5(out[0x290], id ptr, id len, &SharedString)`. Children go in its Div at `+0x188`, its click callback is at `+0x220` |
| Clickable into element | `0x7941e50(out, &Clickable)` |
| Deferred into element | `0x51ca910(out, &Deferred)`. A Deferred is `{child: AnyElement, priority: u64}` and is drawn after everything else |
| a Div's interactivity | `0x78cf370(&Div)`. `+0x4df` is the hitbox behaviour, 1 BlockMouse (Discord's floating layers set it); Endcord writes 2, BlockMouseExceptScroll |
| Icon into element | `0x73c8980(out, &Icon)`. An Icon is 0x40 bytes: `[0] = 2`, `+0x20` size 3, `+0x28` a theme colour word, `+0x38` the icon's number, `+0x3b = 1` |
| theme | `0x790c520(&App)`. Its colours are at `+0x18` (`+0x40` or `+0x10` by the tag at `+0x10`), and icons use the word at `+0x6a4` |
| redraw | `App::notify` `0x798a040(&mut App, entity index, version)` |

How they were found:

- Into element. Each `mana_html::hosted` component has one "into element" function that loads its type name
  (`mana_html::hosted::Button`, `…::display::Card`, `…::display::Divider`) next to its size. The Switch's is the one
  already in use, which confirms the pattern.
- Card. Discord's community-overview settings page calls `Card::new`, sets `+0x299 = 1` and a flex column in the card's
  own `StyleRefinement` (its first field), pushes children through `0xe4d5cd` (`add rcx,280h`, the children `Vec`), and
  turns it into an element. The Card's render reads `+0x299` to add the theme's padding, and `+0x298` and `+0x29a` for
  its look and size.
- Card padding. Setting `+0x299` does not pad a card (seen live), so the padding is written into the card's style.
- Button. The login screens build one with a per-crate copy of `Button::new` (identical code at `0x2fae9ae` and
  `0x2ff7e2f`), run `0x7a28870` on its inner element, and set the click callback at `+0x270`. The multi-step modal's
  secondary button sets `+0x222 = 1`, and its "next" button leaves it 0.
- Style fields. `StyleRefinement`'s `Debug` impl names each field next to the offset it reads: the text refinement +0
  (its `color` +0x88), `flex_grow` +0xf0, `flex_shrink` +0xf8, `opacity` +0x100, `padding` +0x198, `gap` +0x1b8,
  `min_size` +0x1f8, `flex_basis` +0x238, `flex_wrap` +0x276, `display` +0x277, `flex_direction` +0x278, `align_items`
  +0x279. The values follow taffy's enums (`Display::Flex` = 1, `FlexDirection::Column` = 1, `AlignItems::Center` = 4,
  `FlexWrap::Wrap` = 1), which the setters and the code's own writes confirm. An `Option<f32>` is `{tag u32, f32}`. A
  length is `{tag u32, f32}` with tag 0 for pixels and 2 for a fraction, so `flex_1`'s basis is the word 2 and
  `min_w_0` the word 0 (both seen in Discord's own setters). An `Option<Hsla>` is `{1u32, h, s, l, a}`.
- Text styles. The variant indexes the typography table, whose names and sizes are stored in order: 1
  `heading-xs/semibold` 14 px, 7 `heading-lg/semibold` 20 px, 9 `heading-xl/semibold` 24 px, 14 `body-xs/semibold`
  12 px, 15 `body-sm/normal` 14 px, 16 `body-sm/medium`, 19 `body-md/medium` 16 px. A Text's own `StyleRefinement` is at
  `+0x10`.

### Callbacks

A Switch's change callback is an `Rc<dyn Fn>` at `+0x240`/`+0x248`, and a Button's click callback one at
`+0x270`/`+0x278`.

- Endcord's box is a leaked `{strong: 1<<48, weak, control}` that is never freed. Switches and buttons are numbered in
  the order they are drawn, which is the order `Page::controls` lists them.
- The vtable is `[null, 8, 8, f, f, f]`, one for switches and one for buttons.
- Discord calls a switch's `f(rcx = &control, dl = new value, r8 = Window, r9 = App)` and a button's
  `f(rcx = &control, rdx = &ClickEvent, r8 = Window, r9 = App)`.
- `f` carries out the control through `common::page::act`, which writes `config.json` or `settings\<id>.json`, the files
  the loader watches. Then it calls `App::notify` with the settings view's entity, read from the view's `Context` while
  drawing, so the view redraws.
- An open button opens a folder or file in Explorer, or an address in the browser.
- Relaunch Discord starts the `endcord-launch.exe` next to the DLL with `--restart --exe <this Discord> --home <home>`
  (and `--plain` for safe mode). It runs outside Discord's process group, with no window, breaking away from Discord's
  job when that's allowed, so it outlives the Discord it closes.

### What each page holds

| Page | Header | Blocks |
|---|---|---|
| Endcord | The version, a red line only when `status.json` reports a problem, and Relaunch Discord | A card when this start runs with plugins held back after starts that ended early, one for what the crash guard turned off, and one for plugins that didn't start or logged five errors or more. General: Start with Windows, Start minimized, "Position in the settings sidebar" (a drop-down of the six places above), Language (English or Türkçe; the sidebar follows at the next start), Endcord folder, Plugins folder, Install a plugin from a link (the https link to a .js file, copied first; it arrives turned off), and Update plugins from their links once any came that way (a copy asking for more permissions waits until it is installed again). Developer: Debug logging, Crash probe, Log, Reload plugins, Clear cache, Copy diagnostics (versions, hooks, plugins in trouble, the plugins slowest to start, largest and longest running, and the last sixty log lines, with the user folder shortened to ~), and a note on what this start cost. Troubleshooting: Safe mode, then the five newest settings snapshots with Restore. About: Endcord server, Source code, and whether this Discord build was tested with this Endcord |
| Plugins | Counts: Enabled, Disabled, New (when there are any) and Total. A count picks which plugins show, and picking it again shows them all | A restart card when one is needed. A search box with two drop-downs. "Show all" also offers enabled, disabled, new, and "Show your plugins" when you have your own, and follows the counts. "Filter by tags" takes several tags at once, and a plugin needs every one. Then a card per listed plugin, two to a row, popular first and then by name, so turning one on doesn't move it. A card has the name, tags (blue POPULAR, green NEW, dimmed YOURS for your own, gold RISKY for one with a warning), a settings gear, the switch and the description. A plugin's settings list what it may reach and the plugins it doesn't combine with; turning it on turns those off. Under the cards, Profiles: saved sets of plugins with Switch and Forget, Save for the ones on now, and the Popular, Privacy and Streaming packs with Add. With nothing on, the header points at the packs |
| Custom Profile | "Unsaved changes" in gold, "CustomProfile is off" in red, or Saved or On. The buttons: Save and Discard while something is unsaved, CustomProfile's page buttons (Share with other Endcord users, which saves first, and Join the Endcord server), and Reset, which puts the page's settings back to be saved too. There are always three or more, so they sit on their own line under the title | A switch to turn CustomProfile on while it is off. Then CustomProfile's settings marked `page: "profile"`, under their `section` titles in the plugin's `order`: on/off settings with a Discord icon (`icon`), pick-one settings as buttons (four choices or fewer), a drop-down (up to sixteen) or a drop-down with a search (more than sixteen), text fields, and colour settings. While something is unsaved, a gold card with Save ends the page |
| Updater | `Endcord Phoenix v<version>`, the last check in its colour, "Check for updates" and "What's new". "Check for updates" runs `endcord-launch --check-update`, which asks GitHub and downloads a newer release for the next start | Settings: Update automatically, Include pre-releases, a note for a problem, a staged update or a skipped version, and "Go back to v…" after an update, which runs `endcord-launch --rollback --restart`. Safety: the release signature, the installed files against what the last update put in, and the kept version, each "waiting" until checked |

The filter, the tags, the open drop-down, the open settings panel and the search are kept in the loader while Discord
runs (`page::View`). The search empties when the page closes.

### The settings panel

A plugin card's gear opens a panel in the card's row, just under its title line, over the cards below. It has the
plugin's name, a close cross, a switch per on/off setting, a row of buttons per pick-one setting, a text field per number
or text setting, the plugin's own buttons, and a line per permission it declared ("Can connect to other websites"). A
plugin with none of these has no gear. The cards behind it dim, and a click on the panel never flips a card under it.

The panel is `position: absolute`, in a box that blocks clicks but lets the scroll wheel through (hitbox behaviour 2,
BlockMouseExceptScroll, which Discord's own floating layers use), so a panel taller than the window scrolls with the
page. Discord paints a div's children in the order they were added. With a panel open, the rows are added bottom row
first into a `flex-direction: column-reverse` column, so each row paints over the rows under it and the panel over the
cards below it. The column gets bottom padding as tall as the panel can be, so a panel opened low down isn't cut off.
The first version used gpui's `Deferred`, and in the live Discord the cards dimmed but the panel never showed.

### Drop-downs

A drop-down is a Clickable with the field look: darker than the page, 8 px corners, a 1 px border, blue while open. It
shows the picked choice, or a faint placeholder, and a chevron (ChevronSmallDown 0x75, ChevronSmallUp 0x78 while open).
A click opens the list under it: the choices in a rounded box, the picked ones washed in the brand colour with
CheckmarkSmall (0x6f). The list takes its place in the page and pushes what is under it down rather than lying over it,
because a Discord Card may clip what overflows it and the drop-down in General sits in one. Picking a choice closes it,
except the tag filter, which stays open for more. Any other control closes it.

A pick-one setting with more than sixteen choices opens into a search field (a magnifier, what is typed, a caret) over
the first 40 choices whose label has every word typed, then "N more. Type to narrow them down." Opening it sends keys to
its search through the key hook below. A click elsewhere stops the typing and keeps the list open, Escape closes it, and
picking a choice closes it. Closed, the page carries only the picked label, so a list of 700 doesn't make 700 controls.

### Typing

Discord's own text field needs an entity Endcord can't make yet (see [Not done yet](#not-done-yet)), so the search box
and the text fields are Clickables that show the text, a caret and, for the search, a cross. A `WH_GETMESSAGE` hook on
Discord's UI thread takes the keys while one is clicked. It goes in from the watch thread as soon as Discord's window
shows, since a thread of this process can be hooked from any of its threads.

While a field has the keys, the hook turns each key press into a key for the field and hands Discord `WM_NULL` instead.
Characters come through `TranslateMessage` as `WM_CHAR`, with surrogate pairs joined. Backspace and Ctrl+Backspace
delete, Ctrl+V pastes the clipboard's first line, and Escape, Enter and Tab stop. Modifiers and Alt combinations pass,
so Discord's idea of the held keys stays right and AltGr characters arrive. A mouse click anywhere stops it, and a click
on the field starts it again.

In a setting's field, Enter saves what was typed, Escape keeps the old value, and pressing another control keeps the
text. A number is saved as a number. A value the plugin wouldn't take (out of range, or not one of its choices) reads as
the default.

The page is asked to redraw through `App::notify`, but only while nobody holds the App. The App sits in a `RefCell`
whose flag, just before it, was seen at -1 while drawing (the layout check) and reads 0 between Discord's handlers.

A plugin matches the search when every word typed is in its name, its initials ("ml" is Message Logger), its id,
description or tags, or, from three letters on, one of its settings' descriptions. Case doesn't matter.

### Custom Profile

The Custom Profile row shows only while CustomProfile is on. The sidebar's per-id filter, already hooked to list
Endcord's rows, answers no for it while the plugin is off. The watch thread keeps that current every second, and the
page's own switch at once.

The page holds its changes in `View::unsaved` until Save writes them all to CustomProfile's settings file at once. A
setting put back by Reset is left out of the file, and the loader then hands the plugin its default. The watch thread
applies the file on its next tick, then hands the plugin `saved` (or the button that saved first, Share with other
Endcord users), so the plugin acts on what was saved. Typing into a field and pressing Save keeps what was typed.

A colour setting is a field with the colour and its `#rrggbb` that opens a picker, and a cross that clears it. The
picker is laid out like a browser's:

- a square of shades of one hue, drawn as two of gpui's linear gradients (white to the hue left to right, clear to
  black top to bottom over it), with 21 × 12 clear cells over them, each a colour to pick, and a ring on the one
  nearest the colour set
- an eyedropper, the colour in a circle, and a bar of 36 hues, each a short gradient
- the colour's numbers as R G B, H S L or one hex field (a click types into one, and ArrowsUpDown switches between the
  three)
- 24 colours to pick

The gradients write gpui's `Background` into the style: tag 1 (linear gradient) at +0x150, colour space 0 (sRGB), the
angle at +0x18 (CSS degrees), and two stops at +0x1c (an `Hsla`, then its position from 0 to 1). Those offsets are the
ones the quad shader's own reflection gives, checked by `settings_map`'s real-build test. The eyedropper waits for the
next left click on Discord's UI thread, which the key hook sees first. The click doesn't reach Discord, and the screen's
pixel under it (`GetPixel` on the screen's DC) becomes the colour. Escape or a right click puts it away.

A setting's `icon` names one of Discord's icons. The page reads each name's number from Discord's icon-name table at
start (`native_map::icon_numbers`). `ICON_NAMES` keeps the measured numbers, used only on the measured build if the
table can't be read. Elsewhere the page then draws no icons rather than guess.

### Restart required

A plugin that declares `restartNeeded`, or a setting that does, puts a card at the top of the Plugins and Custom
Profile pages when it is turned on or off or changed while Discord runs: a Warning icon, "Restart required" in gold,
"Restart Discord to apply changes to" and the plugins' names, and a Restart button that relaunches Discord.

### Hide Endcord

With the Hide Endcord plugin on, F8 takes the group out. The sidebar loop's bound is set back to Discord's own count and
the table copy holds only Discord's groups, so the list is exactly Discord's. F8 again, or turning the plugin off, puts
the group back where the config says. It runs on the UI thread between messages, like moving the group, through the
same key hook.

### Start with Windows

A `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value named "Endcord Phoenix" runs
`endcord-start.exe --home <home> --exe <this Discord> [--minimized]`. `endcord-start` has no window. It starts
`endcord-launch` with the same arguments and no console. `--minimized` makes the launcher minimize Discord's window once
it shows. The loader writes or removes the value when the switch changes, and again at every start so it follows the
install.

### Developer

- Debug logging writes each event handed to the plugins (its name, size and what came of it, never its contents) and
  each request decision to the log.
- Crash probe is `ENDCORD_CRASH_PROBE` as a setting, read at start.
- Clear cache deletes `cache\`, so the next start maps Discord again.
- Reload plugins sets a flag the watch thread reads on its next tick. It forgets every plugin, so the next sync loads
  each one again from its file and starts the ones that are on.

The loader goes on the network for plugins' `net.fetch`, for sounds plugins play (`ui.playSound`, kept in
`cache\sounds`), for plugins installed or updated from a link, and once for oneko's cat: its sprite sheet, from a
pinned address, through WinHTTP, kept in `cache\oneko.gif`. `endcord-launch` checks for updates.

### Other builds

Each builder is found from a unique prefix of its own code. Seven have identical copies elsewhere (`push_child` has
518), so they are found from a unique call instead. `card_push`'s two copies differ only in what they call, so its
check includes the code it calls. A match is used only if its whole body, call targets and rip-relative addresses
masked, hashes to what was measured. Two layouts are pinned the same way: `StyleRefinement`'s Debug impl, and a
floating layer setting the hitbox flag right after a call to `interactivity_of`. On the measured build the full search
takes about half a second, and its result is cached per build.

If anything changed, the pages stay off and the rows open Endcord's folder. To measure again, run the `native_shapes`
example on a build where the addresses are known. To find them on a new one, start from the anchors above and the
ones noted in `native_map.rs`:

- the type-name strings inside each "into element" function
- `div()` being the most-called 0x88-byte builder
- Party Mode's page (`user\party_mode.rs`), which uses the same chain
- the login screens and the multi-step modal for the Button, and the community-overview page for Card and Divider

## Live-test checklist

Run these in order. Use `ENDCORD_CRASH_PROBE=1` for any step that could crash: it logs the faulting address to
`%APPDATA%\EndcordPhoenix\logs\endcord.log`. Each step names what to look for in that log.

1. Map and rows.
   - Log: `settings: the in-Discord page is ready`.
   - Discord: User Settings shows "Endcord Settings" with its rows and icons above the Nitro section, or where
     "Position in the settings sidebar" says.
   - Log: `settings: Endcord Settings group added at … as group 1`.
2. Layout.
   - Click "Endcord": a header card (title, version line, Relaunch Discord), then General, Developer, Troubleshooting
     and About. Every card has room inside, and no text runs out of its card.
   - If it crashes, the probe names the builder. Check it against the table above.
   - If the status line or the tags aren't coloured, the text refinement's colour is off. Nothing else depends on it.
   - Click "Plugins": the counts in the header card, then on the page the search box and the two drop-downs, then
     plugin cards two to a row, the same width, scrolling to the bottom.
   - Click "Custom Profile" with CustomProfile on: the header's buttons sit on their own line under the title.
   - Click "Account": the page closes and Account works as normal.
3. Switches and buttons.
   - Turn a plugin on: its card stays where it is, `config.json` says so within a second, and the log says the plugin
     started.
   - Press a count: the list follows, the count turns primary, and the Show drop-down reads the same. Open "Filter by
     tags" and pick Privacy then Chat: only plugins with both show, and the field reads "Privacy, Chat".
   - Click the search box: its border turns blue and a caret shows (the log at start says `the key hook is in`). Type:
     the cards narrow with each key. Try Backspace, Escape and a click elsewhere. If keys only show after the mouse
     moves, the log says why (`the App's cell wasn't confirmed`).
   - Press a card's gear: a panel opens over the cards under it and the cards dim. A click on the panel never flips a
     card under it. Flip an on/off setting, pick another choice and type a number: `settings\<id>.json` follows, and
     the log shows no "not applied". The cross or the gear closes it.
   - On the Endcord page, open "Position in the settings sidebar" and pick another place: the list closes and the
     group moves. Turn Start with Windows on: the log shows the command it runs. `endcord-start.exe` must be next
     to the loader.
   - Turn Hide Endcord on and press F8: the group goes (log: `Endcord hidden`). F8 again brings it back.
   - Turn oneko on: the panda walks after the pointer over Discord and sits by it. The cat and the puppy join from its
     settings (log: `the cat's sheet is in`).
   - Reload plugins: the log says `reloading every plugin`, then each plugin that is on starts again.
   - Plugins folder's Open button opens the folder in Explorer. Source code's GitHub button opens the browser.
   - Relaunch Discord: Discord closes and comes back with Endcord within a few seconds. If it closes and stays closed,
     the launcher died with it. Check the log for `relaunching Discord`.
   - Safe mode's Restart brings Discord back without the Endcord rows.
   - If a button draws but does nothing, the click callback's offset or signature is off.
4. Fallback. Start once with `ENDCORD_NATIVE_PAGE=0`. A row click after the first 45 s opens Endcord's folder, and
   Discord stays on the page it was on.
5. Updater.
   - Publish a test release with a higher version.
   - Start through an installed `endcord-launch`: it prints `downloading Endcord …` then `updated Endcord to …`.
   - Discord's Updater page says "Up to date".
   - "Go back to v…" restarts Discord on the previous version. If it can't, the Updater page says why in red.
6. Starts that end early. Close Discord from Task Manager within 30 s of starting it, three times. The fourth start
   shows "Plugins are off for this start" on the Endcord page, with the plugins turned on since it last stayed up.
   Relaunch brings them back. Closing Discord normally, or with Relaunch, never counts.
7. Language. Pick Türkçe under General: every page and the plugins' settings switch at once, plugin names and what you
   typed stay as they are. Relaunch: the sidebar's heading and rows follow.

## Rules

- Clean-room: no code from Sunbird or other Phoenix projects. Ideas from their documentation only.
- Every locator has a real-build test.
- A step that doesn't check out turns its feature off. It never guesses.
- Out of scope: build expiry, staff flags, and any change to Discord's access checks.

## Not done yet

- Discord's own text field. Discord's text field (`hosted::EditableText`, `SearchBar`, `TextInput`) is bound to a model
  entity its caller owns. EditableText reads an `Entity<…>` at `+0x228` and checks its TypeId against the constant at
  `0x130200b0`, used in 398 places, so using it needs Endcord to create that entity inside Discord through the model's
  own `App::new` instantiation. `0x7d2e4a0` makes an `EditableTextState` from a boxed builder, and keyed state lives in
  `0xa1bb110`. The model type itself is still to be named. Until then the fields take their keys through the message
  hook, with no text selection or caret movement.
- A real modal. Discord's modals are views pushed onto its modal stack, which needs the same entity creation. Plugin
  settings use the panel above until then.
