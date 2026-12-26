# Changelog

## Unreleased

What the `architecture` branch adds over `main` (420c8b8).

### Platforms

- Linux x86-64 is a full target: the loader hooks the gateway, messages, voice state, profiles, attachments, typing,
  Member Since, telemetry blocker and the native Message Logger hooks, draws the settings pages, and the launcher
  handles `--install`, `--restart`, updates and rollback. Plugins can hold F1 to F12 back on Linux too.
- Windows x86-64 gets `endcord-launch --install` and `--uninstall` with a Start menu shortcut and Apps & Features entry.
  The checker uses the platform's own measured tables when reading PE or ELF images.
- Windows x86-64 and Linux x86-64 are the release targets. macOS, Android and iOS are set aside for now and aren't built,
  tested or released.
- Page builders and the serde hooks are measured for Phoenix 2.0: Windows Stable `cd130163-21f0d000-21f0b8cc` and
  PTB, Windows Canary `489db426-23ca9000-23ca8379`, and Linux Canary 2.0.102220/102221. The newer message and
  attachment serializers return through a hidden pointer on those builds, which the hooks detect and follow.
- Windows Phoenix 2.0 has its own measured page tables, layout constants and Canary overrides; the base checker reports
  all 15 checks passing on Stable, PTB and Canary, and `--full` also verifies the Message Logger menu, local update
  receivers and deleted colour on all three. Linux Canary 102221 adds its relocated message menu layout and deleted
  colour builder.
- `endcord-check` and its `--full` mode verify every locator and the Message Logger hooks against a build on disk. A
  workflow checks the latest Canary every three hours, and release packages are gated on Stable and PTB checks.

### Plugins and settings

- CustomProfile reads the whole #profiles channel as the signed-in user instead of only live messages and a mirror,
  pages through every message, applies thousands of profiles in batches, and has a "Refresh shared profiles" action.
  The mirror stays as a fallback when the channel can't be read. Sharing posts to #profiles directly and falls back to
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
- Each plugin runs in its own JavaScript runtime with its own time and memory limits, storage cap (16 MB) and
  request slots, and reaches only what it declares in `permissions`. Secrets are redacted from logs and errors.
- `minEndcord`, `platforms`, `conflicts` and `warning` in a plugin's definition; `ctx.platform`, `ctx.endcordVersion`
  and `ctx.language` at runtime.
- Privacy settings: block Discord telemetry, strip tracking parameters from opened links, and an offline mode that
  stops Endcord's own network requests.
- Plugins can be installed from a copied link and updated from it, settings snapshots can be restored, and diagnostics
  can be copied for a bug report.
- The plugin settings modal, filters, layout and text were reworked, and the native page code was split by concern.

### Updates

- Files are downloaded one by one and installed only if each matches `SHA256SUMS` and is a whole binary of the right
  kind.
- Go back to the version before the last update, from the Updater page or `endcord-launch --rollback`. An update that
  keeps ending early, even with plugins held back, is undone on its own.
- Signed updates: once release keys are set up ([RELEASING.md](docs/RELEASING.md)), nothing is installed unless
  `SHA256SUMS` is signed, and the signature covers the version.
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
