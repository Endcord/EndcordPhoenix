# In-client settings page

Status: **the sidebar section is in.** With `ENDCORD_SIDEBAR_ENTRY=1`, Discord's own user-settings sidebar shows an
**"Endcord Settings"** group with the entries **Endcord, Plugins, Themes, Updater**. Each is clickable, selects without a
crash, and (for now) draws the Account page as a placeholder. Content for each entry is the next step.

This is ROADMAP Phase 5. The roadmap says to start it only once the rest is steady, and to pick a few features rather
than chase the plugin list.

## How the sidebar section works (`crates/loader/src/settings.rs`)

The sidebar reads its sections from a table of six groups at image `0x13051fb0`, each 0x40 bytes:
`+0x00` discriminant (0 = visible heading, 1 = hidden), `+0x08`/`+0x10` the i18n heading **key**, `+0x18`/`+0x20` the
**resolved heading text** (the one that shows), `+0x28` a hash, `+0x30`/`+0x38` the group's section-id run (pointer and
length). The sidebar loops while its byte offset is below `0x180` (`cmp rsi,180h` at `0x282809`), and loads the table
base with two `lea`s (`0x28281d`, `0x2828f1`).

The loader, in init:
- builds a **seventh group** in a fresh allocation near the image: the six real groups copied verbatim, then our group
  with heading text "Endcord Settings" (copied from a visible-heading template, disc 0) and a run of our entry ids;
- raises the loop bound to `0x1C0` and repoints both `lea`s at the new table;
- our entry ids are **0x20–0x23**, above every id Discord's own sidebar uses (its run ids stop at 0x1d), so they can't
  collide with a real section or double-list;
- hooks four functions so the ids behave: `sidebar.filter` (`0x810c6da`, lists our ids), `settings.sections`
  (`0x8300137`, answers our ids with their labels), `settings.section_view` (`0x2786fb`) and `settings.section_load`
  (`0x2748c5`) — both dispatch on the id and would crash on an id Discord doesn't know, so our ids are dispatched as the
  Account placeholder with the id restored afterwards (so the sidebar keeps our entry highlighted).

Every address is checked (exception-table bounds, or the exact instruction bytes) before it is patched, so a different
Discord build is refused rather than mis-patched. None of this touches Discord's access checks. `ENDCORD_CRASH_PROBE=1`
adds a vectored handler that logs any fault's address, for debugging.

### Icons
Each entry's row icon comes from the per-id flag table at `0x13056a44` (indexed by section id). The loader relocates
that table near the image (copy + our four flags appended) and repoints the one `lea` that loads it, so our ids get a
chosen icon: Endcord `</>` (Developer), Plugins chain (Connected Apps), Themes palette (Appearance), Updater controller
(Registered Games). These are Discord's own built-in icons — the nearest fits. **Endcord's custom SVG icons from the
Electron client can't be used here**: Phoenix is native gpui, not a web/DOM client, so there is no place to drop a React
SVG component. A closer icon can only be another value from Discord's built-in set.

### Left to do: content
Each entry still opens the Account page as a placeholder. Real content (a Plugins list with switches, Themes, Updater)
has to be **rebuilt as native gpui**, not ported from the Electron client — that client is React/DOM injected into
Discord's web build, and Phoenix has no web layer. The data model is ready in `crates/common/src/tab.rs` (plugin rows +
switch, writing the same `config.json`); what remains is drawing those rows with Discord's own native row/toggle
builders in the section view.

## What we want (original plan)

## What we want

An Endcord entry in Discord's own settings sidebar that opens a page inside Discord, with:

- the plugin list with on/off switches,
- the active profile,
- a button that opens the control panel.

The page reads and writes the same files the panel does (`config.json` and `settings/<id>.json` under the Endcord home),
so the two can't disagree.

## Ground rules

- **Clean-room.** We design this ourselves. Other Phoenix projects may be read for their documentation ideas only.
  No code is copied or ported from them.
- **Out of scope:** build expiry, staff flags, and any change to Discord's access checks. The settings
  page never reads or writes them, and no locator for them is added here.
- **Every locator has a test against a real build** (ROADMAP rule). A locator without one is not merged.
- **Only one function per locator.** A locator that matches more than one function writes nothing, as the loader does now.

## Locators found

Build: the installed Phoenix `Discord.exe` (512091064 bytes, modified 3 Dec 2026 13:02). Its fingerprint in `status.json` is
`407236a9-1e8a2000-1e866d4d`. An older note said `dc603c93-1ef36000-1ee6c2a8`; the RVAs below still match this exe. Manifest:
[manifests/phoenix-settings.json](../manifests/phoenix-settings.json), not loaded by the loader yet. Check it with:

```powershell
cargo run --release -p endcord-sigscan --example report -- "C:\Users\qwe\AppData\Local\DiscordPhoenix\app\Discord.exe" manifests\phoenix-settings.json
```

| Locator | Resolves to | What it is | Constraints |
|---|---|---|---|
| `settings.sections` | `0x8300137..0x83008ce` | Per-section lookup: a jump table on the section id that returns each section's label, key and a 64-bit id. Called by 22 functions. | `uses_str`: Gift Inventory, Server Boost, Activity Privacy |
| `settings.sidebar` | `0x28139a..0x284207` | The user-settings sidebar host. Its source is `nav\settings\user\host\sidebar.rs`. It calls `settings.sections` (at `0x282a64`, `0x282ad3`) and holds the `logout_sidebar_item` / `Log Out` strings. | `in_file` `user\host\sidebar.rs`, `uses_string` `logout_sidebar_item` |
| `settings.section_view` | `0x2786fb..0x27aacb` | The user-settings view render. Its source is `nav\settings\user\host\section.rs`. It reads the current section byte (see below) and renders the selected page. | `in_file` `user\host\section.rs` |

All three are unique on this build. The real-build test is `crates/sigscan/tests/phoenix_settings.rs`. It is ignored by
default because it needs the installed Discord. Run it with:

```powershell
cargo test -p endcord-sigscan --test phoenix_settings -- --ignored
```

It passes on the Phoenix build. Pointed at the normal Discord build (`ENDCORD_PHOENIX_EXE`), it fails with
`settings.sections did not resolve`, so it doesn't pass by accident.

## The current section

The user-settings state keeps the selected section as one byte at offset `+0x5D3`. The offset is per build. Found by
scanning every function that uses the displacement `0x5D3`:

- **Reads:** the sidebar host (`0x28139a`, `0x28966f`), the section view (`0x2786fb`), and the load path (`load.rs`).
- **Writes:** `0x274075` and `0x277bb5` store the new section and call the load path (`0x2748c5`). `0x274075` also sets
  a flag at `+0x5D1`. `0x2776a5` takes a section from a helper (`0x276913`), writes it when it differs, and loads.
  `0x276d21` writes it only when it differs, then loads. Its panic locations name gpui's `app.rs`, so that is the
  label it carries. `0x278424` also writes it; it has not been read yet.

So the page switch is the write to `+0x5D3` followed by the load call. None of these is a locator yet:

- `load.rs` names nine functions, so `in_file` can't pick the load path.
- The setters have no strings and no panic locations. A locator for them needs a new constraint: a store to a
  displacement, and a call to a function another locator found. Neither exists in `crates/sigscan` yet.

## What we measured

Earlier anchors, from the same build:

| Anchor | Result | Reading |
|---|---|---|
| `"Log Out"` | 6 matches | Too broad alone. The sidebar's own functions are among the 6. |
| `"Experience"` | no match | Section labels are not plain ASCII literals in every place. |
| `USER_SETTINGS_*_SECTION` (`uses_string`) | no match | Anchors that work on other builds do not transfer here. |
| gateway frame: `"RESUMED"`, `"json"` | one region | Works; the gateway hook is built on this kind of anchor. |

## What sigscan can and cannot do yet

What worked without any new analysis:

- **Panic locations name source files.** Rust leaves each function's source path in the binary. `in_file` matched the
  sidebar host by that path, which needed no data flow.
- **Several `uses_str` constraints together** pick out one table function, because every constraint must hold.

What did not work:

- **Length loads of the form `push imm8; pop reg`.** The sidebar loads `"logout_sidebar_item"` that way. Length checks
  in `loads_immediate_near` only recognise `mov r32, imm32` (B8+r) and `mov r/m32, imm32` (C7 /0), so `uses_str`
  misses it. The manifest uses `uses_string` instead. The fix is a small extension to `loads_immediate_near` in `crates/sigscan/src/lib.rs`. It changes every
  locator, so it needs its own test pass.
- **Register data flow** is still missing. Nothing so far needed it, but finding the item that a section is registered
  under may.

## Sidebar entry (`ENDCORD_SIDEBAR_ENTRY`)

- The sidebar's section ids come from six groups in a table at `0x13051fb0`. Each entry is 0x40 bytes: the run's start
  at +0x30 (absolute), its length at +0x38. The sidebar computes the end as start plus length.
- Groups, as read on this build: `[01 02 03 08]`, `[19 1a 1b 1c 1d]`, six ids from `0a 0b 0c 0e 0f` on,
  `[13 11 09 14 12]`, three ids starting `06`, and `[10 18]`.
- The sidebar walks the groups and asks the sections lookup for 20 of the 25 ids. It never asks for `09`, `0d`, `18`,
  or the entry id `15`, wherever in a group they sit. The entry id added to group 0 or group 3 was dropped the same way.
- The walk's per-id filter is `0x810c6da`. It returns true when the sidebar lists the id, and it tail-calls the
  section key lookup (`0x83008ce`) for a listed id. The walk drops an id when the filter says no. The filter's answer
  depends on a string built by `0xd3e40` from the walk's context. The filter is a plain byte test, not a gate: it
  decides whether a section is listed, and nothing else about Discord's access is involved.
- `ENDCORD_SIDEBAR_ENTRY=1` does three things. It appends the entry id to group 0, it hooks the filter so the entry id
  answers true (every other id gets Discord's answer), and it answers the sections lookup for the entry with the label
  "Endcord". The walk then lists "Endcord" in the sidebar, and clicking it doesn't crash.
- While the entry is selected, the section view is drawn as Account (`PLACEHOLDER_SECTION`) and the state byte is put
  back to the entry id afterwards. The page content for the entry is not built yet.
- Known issue: in a scrolled sidebar the entry shows under Discord's "Staff Only" heading, next to Developer. That
  heading belongs to Discord's grouping, not to the entry. It needs a fix before this ships, because it reads as
  staff-only.
- Returning an empty answer from the section view, instead of drawing Account, made Discord show its error screen.
- The entry is labelled `test` for now. It sits under Discord's "Staff Only" heading, which the owner will change
  personally; the loader does not touch that heading.
- Asking the section view for the entry id itself (`0x15`) draws Discord's Experiments page: a search box and the
  rollout list (`2026-11-…`) with toggles. That page is Discord's rollout list, so it is not used. Any id the view has
  no page for falls back to it.
- The section view's container is set up at `[rbp+460]`..`[rbp+478]` (a text record with a `0x70` value and a length of
  1, not a container). The container object itself is not traced yet, so an empty page can't be built from scratch.
- Calling the page wrapper (`0x78589c6`) ourselves with a zeroed container and a made-up 32-byte body crashed Discord
  (an access violation at address 0, the body bytes read as a pointer). The body must be a real value from Discord.
- Hooking the wrapper to capture a real body found nothing: while the Account placeholder is drawn, the wrapper is not
  called, and the `user.page_view.*` views are not called either. So the Account rows come from another builder. That
  builder is not identified yet.
- `ENDCORD_CRASH_PROBE=1` logs every exception with its address and the return address. It is the tool to use before
  any further experiment that calls into Discord.
- Other section ids were tried as a stand-in for an empty page, and none is empty: `0x04` opens Logged-in Devices
  (with a "Log Out All Known Devices" button), and `0x05` opens Security Keys and Authenticator App. They must not be
  used as placeholders. The placeholder is `0x01` (Account) until an empty page is built on our side.

### Page content: what was checked, and what is blocked

- The section view (`0x2786fb`) builds the page with many indirect gpui calls. The Endcord page would need the same
  element tree, built from outside. That is not done.
- A settings row builder (`0x4a494ff`, from `mana-html/src/hosted.rs`) takes a label and makes one row. It has 125
  callers across the settings pages. Rows alone don't make a page: the container the view puts them in is not traced.
- Discord's bundled web pages (`web/changelog/`, `web/community_intro/`) load from the app's own bundled assets
  (`0x3d71290` builds the path and reads the file). An Endcord page can't be dropped in there without changing the
  installed app's files, so that route is not used.
- Until one of these is done, the entry can only open the placeholder. Its click currently draws Account.
- Composition, as read from the Party Mode row builder (`0xdbc4e`, `user\party_mode.rs`): page builders receive the
  container as their first argument (`rcx`). A row is built with the hosted builder (`0x4a494ff`: container-less,
  takes a label `ptr,len` and a flag, makes a 0x1E8-byte value) and a text builder (`0x5012350`: takes `ptr,len`
  and an id hash). Rows are combined with `0x9d5c0`/`0x9d692`, attached with `0x7c68bf0`, finished with `0x7cdeb29`,
  and appended to the container with `0x78d40f0`, which copies a 0x88-byte element descriptor.
- So an Endcord page means: find the container section view hands to a page builder, build the title and rows from
  our own labels with those builders, and append the 0x88-byte descriptors. The descriptor layout and which value the
  container expects are not confirmed yet. Each guess needs a restart and a click to test.

## What the tab should hold (from the Electron Endcord, `Endcord-main2`)

The Electron client's settings tabs (`src/components/settings/tabs`) are the reference for what a normal Discord client
offers. In order of use for this page:

1. **Plugins** (`plugins/`): a card per plugin with an on/off switch, a profile picker (`Profiles.tsx`), and a detail
   modal (`PluginModal.tsx`).
2. **Themes** (`themes/`): local and online lists (`LocalThemesTab.tsx`, `OnlineThemesTab.tsx`), each theme a card.
3. **Sync** (`sync/`): backup and restore, cloud, and snapshots.
4. **Endcord** (`endcord/`): general settings and notifications.
5. **Updater**, **Diagnostics**, **Patch helper**: later, not in the first version.

The first version draws items 1 and 2 as rows of text with a switch where one applies. The data is the same files the
control panel uses (`config.json`, `settings/<id>.json`, the themes folder).

### Live trace, sub-navigation (this session)

- While the Account placeholder draws, the calls that matter are `section.app` (`0x280a7f`), `section.helper`
  (`0x27867e`) and `subnav` (`0x1fab6d`). `content.element` (`0x71cfbe0`), the system pages and the vec helper are not
  called. So Account's content comes through `subnav`.
- `subnav` builds a Div keyed `"settings-subnav-content"` (a fixed string in the binary), appends its children, and
  writes it to its out pointer. Its first argument-derived call (`0x24b7f3`) clones two `Arc` pointers from the context
  it is given. A zeroed context crashes; two leaked `Arc` blocks with a strong count of 1 don't.
- Calling `subnav` again with the captured key and r9, and an empty context, runs without a crash. The screen still
  shows Account. The likely reason is that gpui reuses the element with the same fixed key, so the new children don't
  show. The next step is a different key or a different parent, which needs a look at how `0x7c68dc0` uses the key.

## Tab data (done, tested)

`crates/common/src/tab.rs` holds what the tab lists, with no UI in it:

- `plugin_rows(paths)`: every plugin the loader knows (built-ins, then user files that replace or add to them), sorted
  by id, each with `builtin` and `enabled` from the config.
- `set_plugin(paths, id, enabled)`: writes the same `config.json` the control panel writes. An invalid id is refused
  before anything is written. The loader picks the change up on its own sync.

Its tests run with `cargo test -p endcord-common`: nine pass.

Themes: there is no theme support in the native client, so the tab has no theme rows yet.

Not done: drawing these rows inside Discord's settings. That needs the page build, which needs a live check on screen.

## Plan

Each step is a separate change, and a step starts only after the previous one is verified in a real Discord.

1. **Locator research, no hooks.** Partly done: `settings.sections`, `settings.sidebar` and `settings.section_view`
   resolve uniquely and have a real-build test. Still to find: the page switch (the setters above need a new sigscan
   constraint before they can be locators) and the exact spot in the sidebar where an item is added. The sidebar host
   is found, but the position inside it is not, so the injection point is not settled yet.
2. **Read-only spike. Works.** With `ENDCORD_SETTINGS_SPIKE=1` set, the loader hooks the ten probes in
   `crates/loader/src/settings.rs`. Each detour forwards its six argument words unchanged, counts calls, and logs the
   first and then every power of two. Opening User Settings now fires them: `user.view`, the four page wrappers,
   `settings.sidebar`, `settings.section_view`, both callers, and `settings.sections` (256 calls on one open). So the
   settings path runs through these functions. Earlier zero counts were wrong: the patches weren't in memory.

   Earlier runs failed to land patches. The cause wasn't pinned down. The hook crate now reads the patch back before it
   reports success, and refuses a page that isn't writable (copy-on-write counts as writable). Since then every hook
   has landed, and the gateway detour is entered on each frame.

   The sidebar asks `settings.sections` for 20 section ids on one open. The answer's second word is the label's pointer,
   the third its length, and the fourth a 64-bit id. The labels, in the order asked: Account (0x01), Data & Privacy
   (0x02), Messaging Permissions (0x03), Notifications (0x08), Nitro (0x19), Server Boost (0x1a), Subscriptions (0x1b),
   Gift Inventory (0x1c), Billing (0x1d), Voice & Video (0x0a), Appearance (0x0b), Accessibility (0x0c), System (0x0e),
   Language & Time (0x0f), Registered Games (0x13), Activity Privacy (0x11), Game Overlay (0x14), Connected Apps
   (0x12), Developer (0x10), Account Standing (0x06). There is no Phoenix section in that list.

   The sidebar walks a byte slice of ids: its cursor and end sit in the host's locals at `+0xF20`/`+0xF28`/`+0xF30`
   (`sidebar.rs` around `0x282925`). No copy of that run is in the image, so the slice is built at runtime. Adding an
   Endcord entry means changing that runtime list, and then drawing a page for a new id. Neither is written yet.
3. **Sidebar entry and a static page.** Add the entry and a page with text only. Done when the entry opens the page, and
   closing it returns to the previous page.
4. **Switches.** Turn plugins on and off through the same config file the panel writes. Done when a switch in Discord
   and the same plugin in the panel show the same state after a reload.

## Risks

- **Discord updates move everything.** `status.json` already carries the build fingerprint. When it doesn't match a
  build we have locators for, the page should turn itself off, not guess.
- **A wrong hook crashes Discord.** Hooking GPUI's element tree is the most version-fragile part of the project
  (ROADMAP, Phase 5). The single-match rule above is the guard.
- **Fallback.** If element hooks prove too fragile, reading the UI through AccessKit's tree (ROADMAP) can show state
  without drawing anything. It is read-only, so it cannot host switches.

## Open questions

- Should Phase 5 start now, or after the rest of the roadmap is steady, as ROADMAP says?
- Should the in-client page show the full plugin list, or only the packs and profiles?
