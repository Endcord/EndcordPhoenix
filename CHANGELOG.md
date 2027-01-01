# Changelog

## 0.1.2 - 2027-01-02

### Fixes

- The Linux launcher now prefers a standalone Stable Phoenix install under `~/.local/opt/discord-phoenix` over
  versioned Canary, PTB and Development installs under `~/.config/discord-*`. This keeps Stable selected when Canary
  is also installed, so builds that don't support Endcord's settings rows are not opened by the menu shortcut.

## 0.1.1 - 2027-01-01

### Fixes

- The launcher and checker prefer Stable, then Canary, PTB and Development Phoenix installs on Windows and Linux when
  `--exe` is not given. The Windows Start menu shortcut resolves the current install on each start instead of pinning
  one channel executable. This fixes installs that opened an unsupported Canary build instead of Stable.
- The Windows and Linux release assets now include the signed standalone setup programs. Linux setup asks with
  kdialog or zenity when started outside a terminal. Both setup programs can update or repair an existing per-user
  install and rewrite its menu entry.

## 0.1.0 - 2027-01-01

### Platforms

- Linux x86-64 is a full target: the loader hooks the gateway, messages, voice state, profiles, attachments, typing,
  Member Since, telemetry blocker and the native Message Logger hooks, draws the settings pages, and the launcher
  handles `--install`, `--restart`, updates and rollback. Plugins can hold F1 to F12 back on Linux too.
- Windows x86-64 gets `endcord-launch --install` and `--uninstall` with a Start menu shortcut and Apps & Features entry.
  Launcher and checker discovery prefer current versioned Phoenix installs (Canary, PTB, Stable) and fall back to the
  older standalone app. The launcher verifies injected modules through PSAPI, and the telemetry hook keeps the Rust
  return ABI on Windows x64 so blocked requests return cleanly. The settings section lookup writes the 24-byte
  `SharedString` answer used by Phoenix 2.0 instead of the old five-word answer. The native settings page selects the
  `SharedString` overloads of `Text::new` and Switch label/description on Windows, so Discord moves those values
  instead of running the `String` destructor on a shared-string tag and pointer. The checker uses the platform's own
  measured tables when reading PE or ELF images.
- Windows x86-64 and Linux x86-64 are the release targets. macOS, Android and iOS are set aside for now and aren't built,
  tested or released.
- Page builders and the serde hooks are measured for Phoenix 2.0: Windows Stable `cd130163-21f0d000-21f0b8cc` and
  PTB, Windows Canary `489db426-23ca9000-23ca8379`, and Linux Canary 2.0.102220/102221. The newer message and
  attachment serializers return through a hidden pointer on those builds, which the hooks detect and follow.
- Windows Phoenix 2.0 has its own measured page tables, layout constants and Canary overrides; the base checker reports
  all 16 checks passing on Stable, PTB and Canary, and `--full` adds the Message Logger menu, local update receivers and
  deleted colour checks. Linux Canary 102221 adds its relocated message menu layout and deleted colour builder.
- `endcord-check --full` passed all 17 shipped checks on the six local x64 Stable/PTB/Canary executables. Linux Stable
  2.0.102204 and PTB 2.0.102199 package hashes also match their manifests; those two packages carry the same executable
  and differ in packaging files. These are static checks, not live client tests. Compatibility CI pins all six
  channels/platforms and checks their package hashes.

### Plugin platform

- Message edits now pass through `http.onRequest` as `PATCH /channels/:id/messages/:id`, so text plugins can clean or
  rewrite them too. ZeroWidthSanitizer adds a separate edit switch; PolishWording, AutoVaporwave, ClearURLs,
  EmbeddedURLs, NormalizeMessageLinks, SendTimestamps, TextReplace, WriteUpperCase, AtSomeone and Unindent apply to
  edits as well. Returning false leaves an edit unchanged rather than cancelling it.
- Permissioned `ctx.state` for observed guild, channel, user, relationship, presence and voice metadata, now with guild
  member and role metadata plus richer channel/guild layout fields. Channel Details shows slowmode and voice limits.
- `ui.contextMenu` adds scoped message-menu items and reports unavailable surfaces. Channel Details uses the new state API.
- Plugin settings tabs, grouped draft controls, multiline fields and password masking. Validated declarative plugin
  pages add cards, tabs, headings, text, styled notices and badges, bounded lists, key-value rows, numeric steppers
  and grouped action buttons.
- API version 2 separates gateway observation, gateway interception and UI actions. All shipped plugins declare their
  capabilities; reviewed version 1 plugins remain compatible.
- Third-party `networkHosts` grants tied to reviewed source, permissions and active runtime. Exact public HTTPS destinations only.
- Bounded in-memory PNG, static JPEG, WebP and GIF decoding, PNG and GIF encoding, and rectangle/ASCII bitmap drawing.
  Animation, remote media input and native sound packs are not supported.
- Local portable preference export, preview and confirmed import with an undo file.
- TypeScript SDK with strict checks, typed state, UI settings, declarative pages and media operations, and bundled plugin
  smoke tests in QuickJS.
- Measured candidate history/cache, context menu, composer and theme paths on six x64 binaries. No new native ABI was
  verified, so those surfaces remain disabled. Further call-graph probes identify shared menu helpers and request
  futures without proving target ownership, response lifetime or reversible palette mutation.

### Security and privacy hardening

- Separate `discord-api` from passive/interceptor permissions; allow only the approved built-in profiles-channel
  operations after explicit consent, with rate and concurrency limits. Filter structured sensitive fields at the plugin
  boundary and restrict user overrides to supported display fields.
- Turn automatic updates and Custom Profile network sharing/read options off by default. Constrain plugin destinations,
  native picture hosts, sound URLs, request headers and link schemes; authenticated requests do not follow redirects.
  Linux curl receives sensitive request content through stdin and cancels in-flight requests when offline mode changes.
- Require SHA-256 approval of third-party source before execution, reject built-in ID shadowing, and prevent silent
  replacement of linked plugins or executing disabled unapproved scripts. Show risky plugin warnings on their cards.
- The Privacy section shows session-only plugin network activity: each plugin and host with allowed and blocked counts
  and bytes, held in memory only and clearable from the page. URLs, queries and content are never recorded.
- Protect Unix data and log files, omit plugin-supplied log text and raw diagnostics, and write cached pet images atomically.
  Catalog evaluation cannot read live account data or saved plugin storage. Session lookup is bounded and cools down
  after failures.
- New snapshots contain only plugin switches. The Privacy section shows per-plugin storage size and last write time, and
  offers confirmed cleanup of individual storage files, logs and old installer backup folders on restart. Diagnostics
  can be reviewed before copying. Message Logger supports optional expiry; KeywordNotify defaults to seven days and
  can still notify without saving messages. Local encryption remains a separate proposal.
- Rename the legacy EncryptedMessage display to Legacy Message Obfuscation and make its lack of confidentiality explicit.
  Mark Title and oneko unavailable on Linux until their native implementation exists.
- Opt-in session-only plugin storage and log age retention. Previous disk storage stays untouched in session-only mode.
  An off-by-default encrypted storage experiment has authenticated envelopes and native provider prototypes,
  but is not connected to production readers, writers or migration commands.
- Read-only Windows custom data-folder ACL warnings flag unverifiable paths and unexpected grants without changing ACLs.
- Bounded sound and sprite cache validation rejects malformed or linked assets; pet registration and queue sizes are capped.
  Reload keeps existing settings when a settings file cannot be read.
- Bounds-check the existing read-only theme icon color access. Verify local signed plugin catalog indexes and source
  hashes for confirmed disabled install, update and rollback. Network fetching and freshness enforcement are not shipped.
- Validated with synthetic tests and Linux/Windows builds. Live Windows settings-page checks passed on Development
  2.0.102043. Stable and PTB live UI checks remain blocked by account access. GET message history and arbitrary HTTP
  routes are not intercepted.

### Plugins and settings

- Added WordCount, UnitConverter, DecodeBase64 and ServerInfo, bringing the built-in catalog to 76.
- Added 17 local plugins for observed state search, message links and session bookmarks, Unicode/URL/JSON/CSV tools,
  color contrast and image inspection, bringing the catalog to 93 built-ins.
- Added 30 local tools for observed server/channel/voice state, text conversion and line processing, static image
  transforms and color inspection, bringing the catalog to 123 built-ins. PaletteLibrary previews and exchanges
  named local color palettes, without applying a native theme.
- GlobalBadges retains the previous list when refresh fails, coalesces overlapping requests and retries failed
  refreshes with increasing delays.
- CustomProfile reads the whole #profiles channel as the signed-in user instead of only live messages and a mirror,
  pages through every message, applies thousands of profiles in batches, and has a "Refresh shared profiles" action.
  The optional mirror can serve as a fallback; network sharing and reads now require opt-in. Sharing posts to #profiles directly and falls back to
  copying; channel and mirror reads retry after 429/5xx with the API's `retry_after`.
- `ctx.discord.request` works on Windows and Linux, answered asynchronously by the host with Discord's session token
  kept out of JavaScript, logs and process arguments.
- Ten more plugins from Endcord: RemindMe, MoreCommands, CustomCommands, Moyai, PingNotifications, PolishWording,
  VoiceJoinMessages, Client-Side Block, Sticker Blocker and Silent Message, plus Copy IDs.
- FakeNitro sends stickers you can't use as links, takes their IDs out of the message and shows the links as stickers
  again for you. When Embed Links is missing it shows a notification instead of Discord's permission dialog.
- Plugins can add rows to Phoenix's native message context menu on Windows and Linux (`ui.messageMenu`), and Copy IDs
  uses it for Copy Message ID and Copy Channel ID.
- Native Message Logger actions, deleted-message colour and received update delivery work on Windows and Linux, with
  the history kept when delivery is not confirmed. Elsewhere it falls back to marking deleted messages in the text.
  Its settings add a Clear saved history action for the on-disk copy.
- `ctx.storage.clear()` empties a plugin's storage in memory and on disk, restoring the previous values if saving fails.
- Each plugin runs in its own JavaScript runtime with its own time and memory limits, storage cap (16 MB) and
  request slots, and reaches only what it declares in `permissions`. Plugin-provided log text is omitted.
- `minEndcord`, `platforms`, `conflicts` and `warning` in a plugin's definition; `ctx.platform`, `ctx.endcordVersion`
  and `ctx.language` at runtime.
- Privacy settings: block Discord telemetry, strip tracking parameters from opened links, and an offline mode that
  stops Endcord's own network requests.
- Plugins can be installed from a copied link and checked for updates, plugin-switch snapshots can be restored, and diagnostics
  can be copied for a bug report.
- The plugin settings modal, filters, layout and text were reworked, and the native page code was split by concern.

### Updates

- Files are downloaded one by one and installed only if each matches `SHA256SUMS` and is a whole binary of the right
  kind.
- Go back to the version before the last update, from the Updater page or `endcord-launch --rollback`. An update that
  keeps ending early, even with plugins held back, is undone on its own.
- Signed updates: the release keys are built into Endcord ([RELEASING.md](docs/RELEASING.md)), so nothing is installed
  unless `SHA256SUMS` carries a valid signature that covers the version.
- A Safety section on the Updater page says what was checked, and "waiting" for what wasn't yet.
- `--check-update` respects offline mode like every other request Endcord makes.

### When something goes wrong

- A crash in one of Endcord's hooks turns that feature off on that Discord build until you turn it back on.
- Three starts in a row that end early make the next one run with plugins off, and the Endcord page names the plugins
  turned on since Discord last stayed up.
- A Discord build that moves one hook loses only that feature; the rest still runs.
- One bad value in `config.json` no longer turns every plugin off.
- The engine queue is bounded at 256 jobs. Rejected hooks pass traffic through, expired calls are skipped, and
  Message Logger deletions keep their own reserve.
- Storage read and write failures reach the plugin instead of looking like an empty file or a silent drop.

### Faster

- Discord waits only for the plugins that are on; the rest load a second later.
