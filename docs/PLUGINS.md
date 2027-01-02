# Plugins

The 123 built-in plugins are mostly Endcord's (Electron) plugins rewritten for Phoenix, plus Phoenix-native tools like Copy IDs and Channel Details, embedded in the loader (`endcord.dll` or `libendcord.so`). Each Endcord port follows the logic and settings of its version (`Endcord-main2`), with the changes Phoenix needs listed below. None
needs a token or a patched client. Turn them on in Discord under User Settings, Plugins. A plugin's settings are in
`settings/<id>.json`, and data it keeps is in `storage/`.

The `popular` tag marks Endcord's popular plugins that Phoenix can run.

| Plugin | Id | Description | Tags | Permissions |
|---|---|---|---|---|
| AnonymiseFileNames | `anonymise-file-names` | Anonymize uploaded file names | Privacy, Utility | gateway-write |
| AntiSnitch | `anti-snitch` | Sounds an alarm when chosen people type in your channel or join your call | Privacy, Utility | gateway-read, net, ui-actions |
| AtSomeone | `at-someone` | Mention a random member of the channel | Chat, Fun | gateway-read, requests |
| AttachmentFacts | `attachment-facts` | Shows reported sizes and dimensions of attachments on recent observed messages without downloading them | Chat, Utility, new | gateway-read, ui-actions |
| AutoVaporwave | `auto-vaporwave` | Turn every message you send into fullwidth text | Fun, Chat | requests |
| BlockKeywords | `block-keywords` | Hides messages that contain your keywords, as if their sender were blocked | Appearance, Customization, Privacy | gateway-write |
| BlurNSFW | `blur-nsfw` | Hide attachments in NSFW channels behind a spoiler until clicked | Privacy, Appearance | gateway-read, gateway-write |
| BoldText | `bold-text` | /bold writes your message in Unicode bold, which works where Markdown doesn't | Commands, Fun | ui-actions |
| BypassStatus | `bypass-status` | Still get notifications from chosen people, servers and channels on Do Not Disturb | Notifications, Utility | gateway-read, ui-actions |
| Calculator | `calculator` | /calc does quick math in the chat box | Commands, Utility | ui-actions |
| Category Directory | `category-directory` | List observed server categories with channel counts | Commands, Utility, new | state, ui-actions |
| Channel Details | `channel-details` | Inspect an observed channel and server from the message menu without a network request | Chat, Utility | state, ui-actions |
| ClapText | `clap-text` | /clap puts a clap emoji between your words | Commands, Fun | ui-actions |
| ClearURLs | `clear-urls` | Removes tracking parameters from links you send and receive | Privacy, Utility | gateway-write, requests, net |
| Client-Side Block | `client-side-block` | Hides messages, replies and typing from chosen users without blocking them on Discord | Chat, Privacy, Utility | gateway-write |
| ColorBlend | `color-blend` | Mix two opaque colors by a percentage in sRGB | Commands, Utility, new | clipboard, ui-actions |
| ColorContrast | `color-contrast` | Checks the WCAG contrast ratio of two opaque hex colors locally | Commands, Utility, new | ui-actions |
| ColorConvert | `color-convert` | Convert hex or RGB colors to hex, RGB and HSL | Commands, Utility, new | clipboard, ui-actions |
| ColorSwatch | `color-swatch` | Generate a local PNG strip of up to eight opaque color swatches | Commands, Utility, new | clipboard, ui-actions |
| ColorText | `color-text` | /color writes your message in color using an ANSI code block | Chat, Commands, Fun | ui-actions |
| Copy IDs | `copy-ids` | Adds Copy Message ID and Copy Channel ID to the message menu | Chat, Utility | clipboard, ui-actions |
| Copy Message Link | `copy-message-link` | Copy a canonical Discord message link from its native message menu | Chat, Utility, new | state, clipboard, ui-actions |
| CSVTable | `csv-table` | Converts pasted CSV to a Markdown table for copying to documents and editors | Commands, Utility, new | clipboard, ui-actions |
| CustomCommands | `custom-commands` | Make your own commands: /tags create hi Hello {{name=there}}! then /hi sends it. /tags list and /tags delete too. | Commands, Customization, Utility | requests, ui-actions |
| CustomProfile | `custom-profile` | Customize your display profile and optionally share it with other Endcord users | popular, Customization, Appearance | gateway-read, gateway-write, requests, discord-api, net, users, clipboard, open, ui-actions |
| DecodeBase64 | `decode-base64` | /decodebase64 copies valid UTF-8 text from base64 without posting it | Commands, Utility | clipboard, ui-actions |
| DM Directory | `dm-directory` | List locally observed direct and group message channel IDs | Commands, Utility, new | state, ui-actions |
| EmbeddedURLs | `embedded-urls` | Rewrites TikTok, X and Instagram links you send so their posts and videos embed in Discord | Chat, Utility | requests |
| EncodeBase64 | `encode-base64` | Copies a UTF-8 string as base64 | Commands, Utility, new | clipboard, ui-actions |
| FakeMute | `fake-mute` | Appear muted to others in voice while your microphone stays on. Switch it on in the settings. | popular, Voice, Utility | gateway-write, ui-actions |
| FakeNitro | `fake-nitro` | Send any emoji or sticker as a link and stream in Nitro quality without Nitro | popular, Emotes, Customization | gateway-read, gateway-write, requests, users, ui-actions |
| FakeProfileThemes | `fake-profile-themes` | Profile theme colors without Nitro, hidden in your bio as invisible text | Appearance, Customization | requests, clipboard, ui-actions |
| Friend Finder | `friend-finder` | Find observed friends by username or display name | Commands, Utility, new | state, ui-actions |
| Friend Status | `friend-status` | /friendstatus shows the latest observed friend presence by user ID, without tracking history | Friends, Commands, Utility, new | state, ui-actions |
| GlobalBadges | `global-badges` | Adds global badges from other client mods | Appearance | requests, net, users, ui-actions |
| GoogleThat | `google-that` | /googlethat sends a search link for your query | Commands, Utility | ui-actions |
| HexCodec | `hex-codec` | Encodes UTF-8 to hexadecimal and decodes hexadecimal back to text | Commands, Utility, new | clipboard, ui-actions |
| Hide Endcord | `hide-endcord` | Press F8 to hide or bring back Endcord's settings and buttons. Plugins keep working, and badges stay. | popular | none |
| HopOn | `hop-on` | Opens a link, Fortnite by default, when a message in your channel matches a regex | Fun | gateway-read, open |
| ID Translater | `id-translater` | Turns Discord IDs in messages into clickable mentions | Chat, Utility | gateway-read, gateway-write |
| iLoveSpam | `i-love-spam` | Don't hide messages from likely spammers | Utility, Chat | gateway-write |
| ImageCrop | `image-crop` | Crop a rectangle from a pasted PNG | Commands, Utility, new | clipboard, ui-actions |
| ImageFormat | `image-format` | Convert a small static image to PNG or GIF locally | Commands, Utility, new | clipboard, ui-actions |
| ImagePalette | `image-palette` | Extract up to eight frequent nontransparent colors from a PNG of at most 16384 pixels | Commands, Utility, new | clipboard, ui-actions |
| ImageProbe | `image-probe` | Inspects a small pasted base64 PNG, JPEG, WebP or GIF with the in-memory media decoders | Commands, Utility, new | ui-actions |
| ImageResize | `image-resize` | Resize a pasted PNG using nearest-neighbor sampling (output up to 16384 pixels) | Commands, Utility, new | clipboard, ui-actions |
| ImageTransform | `image-transform` | Mirror or rotate a pasted PNG of at most 16384 pixels without resampling | Commands, Utility, new | clipboard, ui-actions |
| JSONFormat | `json-format` | Formats or minifies pasted JSON without changing its number or string literals | Commands, Utility, new | clipboard, ui-actions |
| JSONKeys | `json-keys` | Copies the top-level keys of a JSON object as a JSON array | Commands, Utility, new | clipboard, ui-actions |
| KeywordNotify | `keyword-notify` | Notifies you when a message matches your keywords or regexes | Notifications, Chat | gateway-read, clipboard, ui-actions |
| LeetText | `leet-text` | /leet rewrites your message in 1337 5p34k | Commands, Fun | ui-actions |
| Legacy Message Obfuscation | `encrypted-message` | Obscures messages for legacy compatibility; provides no encryption or confidentiality | Chat | gateway-write, requests, ui-actions |
| LineDedupe | `line-dedupe` | Removes duplicate lines while retaining the first occurrence and original order | Commands, Utility, new | clipboard, ui-actions |
| LineDiff | `line-diff` | Compares two text blocks separated by a line containing === and copies a line-by-line diff | Commands, Utility, new | clipboard, ui-actions |
| LineNumber | `line-number` | Adds aligned line numbers to pasted text for easier reference | Commands, Utility, new | clipboard, ui-actions |
| LineSort | `line-sort` | Sorts pasted lines by code unit, keeping duplicates and original spelling | Commands, Utility, new | clipboard, ui-actions |
| MarkdownEscape | `markdown-escape` | Copies text with Markdown formatting punctuation escaped, without sending it | Commands, Utility, new | clipboard, ui-actions |
| MarkdownQuote | `markdown-quote` | Quotes or removes one level of Markdown blockquotes from pasted text | Commands, Utility, new | clipboard, ui-actions |
| Member Finder | `member-finder` | Search observed members of your command's server and copy a mention by ID | Commands, Servers, Utility, new | state, clipboard, ui-actions |
| Message Logger | `message-logger` | Keeps deleted messages on screen and shows what edited messages said before | popular, Chat, Utility | gateway-read, gateway-write, ui-actions |
| MessageNotifier | `message-notifier` | Notifies you when chosen users send a message | Chat, Notifications | gateway-read, ui-actions |
| MoreCommands | `more-commands` | /choose, /rolldice, /flipcoin, /ask, /randomnumber, /mock, /morse, /uwuify, /freaky, /slap, /lenny and more faces | Commands, Fun | requests, ui-actions |
| Moyai | `moyai` | Plays a 🗿 sound effect whenever a moyai emoji is sent, reacted, or used as a voice effect in your current channel. | Fun | gateway-read, net, ui-actions |
| My Roles | `my-roles` | /myroles lists your observed assigned roles in the server where you type it | Commands, Servers, Utility, new | state, ui-actions |
| My Voice Status | `my-voice-status` | Show your observed voice state in this server | Commands, Utility, new | state, ui-actions |
| NoBlockedMessages | `no-blocked-messages` | Hides all blocked/ignored messages from chat completely | Accessibility, Chat | gateway-read, gateway-write |
| NoDMWhileStreaming | `no-dm-while-streaming` | Hides DM and Group DM notifications while you are streaming | Privacy, Notifications | gateway-read, gateway-write, ui-actions |
| NoF1 | `no-f1` | Disables F1 help bind | Utility | ui-actions |
| NoProfileThemes | `no-profile-themes` | Completely removes Nitro profile themes from everyone but yourself | Appearance | requests |
| NormalizeMessageLinks | `normalize-message-links` | Strip canary/ptb from message links | Chat | requests |
| oneko | `oneko` | The Endcord panda follows your mouse. A cat and a puppy can join it from the settings. | popular, Fun, Appearance | ui-actions |
| OnePingPerDM | `one-ping-per-dm` | Only the first unread message in a DM pings you. Reading the DM resets it. | Notifications, Customization | gateway-read, gateway-write |
| PaletteLibrary | `palette-library` | Save, preview and exchange named local color palettes without changing the client theme | Commands, Utility, new | clipboard, ui-actions |
| PingNotifications | `ping-notifications` | Notifications for mentions, DMs and friends' messages | Chat, Friends, Notifications, Servers | gateway-read, ui-actions |
| PixelSample | `pixel-sample` | Copy the RGBA hex color of a PNG pixel | Commands, Utility, new | clipboard, ui-actions |
| Place Finder | `place-finder` | Find observed servers and channels by name or ID without opening them | Servers, Commands, Utility, new | state, ui-actions |
| PolishWording | `polish-wording` | Fixes apostrophes, capitals and punctuation in messages you send | Chat | requests |
| Presence Breakdown | `presence-breakdown` | Count observed presence statuses in this server | Commands, Utility, new | state, ui-actions |
| QueryInspector | `query-inspector` | Decodes a URL query string into ordered name and value pairs, including repeated names | Commands, Utility, new | clipboard, ui-actions |
| Relationship Notifier | `relationship-notifier` | Notifies you when a friend, group chat, or server removes you | popular, Friends, Notifications | gateway-read, ui-actions |
| RemindMe | `remind-me` | /remindme <amount> <m\|h\|d> <text> shows a notification later. The command isn't sent, and reminders survive restarts. | Commands, Utility, Notifications | requests, ui-actions |
| ReplyPingControl | `reply-ping-control` | Choose whether replies to your messages ping you, with per-user exceptions | Chat, Notifications | gateway-write |
| ReverseText | `reverse-text` | /reverse flips your message backwards | Commands, Fun | ui-actions |
| Role Finder | `role-finder` | /findrole searches the observed roles in your command's server, without pinging anyone | Commands, Servers, Utility, new | state, ui-actions |
| Role Hierarchy | `role-hierarchy` | List observed server roles in position order | Commands, Utility, new | state, ui-actions |
| SecretGuard | `secret-guard` | Stops a message that looks like it has a token, key, password or card number in it. Send it again to send it anyway. | Privacy, Chat | requests, ui-actions |
| SendTimestamps | `send-timestamps` | Sends times that show in everyone's own time zone. Write a time in backticks or use /timestamp. | Chat, Commands | requests, ui-actions |
| Server Inventory | `server-inventory` | Count observed channels by type in this server | Commands, Utility, new | state, ui-actions |
| ServerInfo | `server-info` | Shows reported server metadata from the message menu | Servers, Utility | state, ui-actions |
| Session Bookmarks | `session-bookmarks` | Bookmark message links in memory for this session; /bookmarks lists, copies or removes them | Chat, Commands, Utility, new | gateway-read, state, clipboard, ui-actions |
| ShipCalc | `ship-calc` | /ship rates the love between two people | Commands, Fun | ui-actions |
| ShowMeYourName | `show-me-your-name` | Display usernames next to nicks, or no nicks at all | Appearance, Customization | gateway-read, gateway-write |
| Signature | `signature` | Adds a signature to the end of your messages | Appearance, Chat | requests |
| SilenceUsers | `silence-users` | Silences @mention pings and server badge counts from specific users. Regular messages and DMs are untouched. | Notifications | gateway-write |
| Silent Message | `silent-message` | /silent sends a message with @silent so it makes no sound or notification | Chat, Commands, Notifications | ui-actions |
| Silent Typing | `silent-typing` | Hide that you are typing | popular, Chat, Privacy | requests |
| SilentEdit | `silent-edit` | Hides "(edited)" on your own edited messages, for you only. Nothing is deleted or resent. | Chat, Utility | gateway-write |
| Slowmode Directory | `slowmode-directory` | List observed channels with configured slowmode | Commands, Utility, new | state, ui-actions |
| Snowflake Inspector | `snowflake-inspector` | /idinfo or the message menu shows the UTC creation time encoded in a Discord ID | Commands, Chat, Utility, new | ui-actions |
| SpaceOut | `space-out` | /spaceout p u t s   s p a c e s   between every letter | Commands, Fun | ui-actions |
| Stage Overview | `stage-overview` | Summarize observed speakers and listeners in stage channels | Commands, Utility, new | state, ui-actions |
| Starify | `starify` | Adds /starify to wrap your message in sparkles ｡ﾟ☆ | Commands, Fun | ui-actions |
| State Health | `state-health` | Inspect the local observed state cache size and truncation | Commands, Utility, new | state, ui-actions |
| Sticker Blocker | `sticker-blocker` | Hides stickers by ID, as if they weren't in the message | Chat, Emotes, Utility | gateway-write |
| Streamer Shield | `streamer-shield` | Hides incoming messages while you share your screen, so a DM can't show up on stream | Privacy, Utility | gateway-read, gateway-write, ui-actions |
| SuspiciousLinks | `suspicious-links` | Warns under a message when a link in it pretends to be a site like Discord or Steam. Nothing is looked up online. | Privacy, Chat | gateway-write |
| TextReplace | `text-replace` | Replace text in your messages. Pre-made rules are in #textreplace-rules on Endcord's server. | Chat, Customization, Utility | requests |
| Title | `title` | Replaces the window title prefix | Customization | ui-actions |
| ToneIndicators | `tone-indicators` | Spells out tone indicators like /srs and /gen in messages you receive | Chat, Utility | gateway-write |
| Translate | `translate` | Translate messages with Google Translate | Chat, Utility | gateway-read, requests, net, clipboard, ui-actions |
| UnicodeInspect | `unicode-inspect` | Copies Unicode code points and encoding sizes, including invisible characters | Commands, Utility, new | clipboard, ui-actions |
| Unindent | `unindent` | Trims leading indentation from code blocks | Chat, Utility | gateway-write, requests |
| UnitConverter | `unit-converter` | /convert 10 km to mi shows the conversion locally | Commands, Utility | ui-actions |
| UnixTime | `unix-time` | Converts seconds or milliseconds since the Unix epoch to UTC and back | Commands, Utility, new | clipboard, ui-actions |
| URLCodec | `url-codec` | Copies encoded or decoded URL components without opening a link or making a request | Commands, Utility, new | clipboard, ui-actions |
| VibeCheck | `vibe-check` | Adds /vibe to drop a random vaporwave mood into chat | Commands, Fun | ui-actions |
| Voice Overview | `voice-overview` | /voiceroster summarizes observed voice occupancy in the server where you type it | Commands, Voice, Utility, new | state, ui-actions |
| VoiceJoinMessages | `voice-join-messages` | Notifies you when a friend joins a voice channel, with who else is there | Servers, Utility, Voice | gateway-read, ui-actions |
| WebcamStartNotifier | `webcam-start-notifier` | Plays a sound when someone enables/disables their camera in a voice channel | Voice, Notifications | gateway-read, net, ui-actions |
| WhosWatching | `whos-watching` | See who is watching your stream | Activity | gateway-read, clipboard, ui-actions |
| WordCount | `word-count` | Shows word and character counts for recent observed messages | Chat, Utility | gateway-read, ui-actions |
| WriteUpperCase | `write-upper-case` | Capitalizes the first letter of each sentence you send | Appearance, Customization, Chat | requests |
| ZeroWidthSanitizer | `zero-width-sanitizer` | Removes invisible zero-width characters from messages to prevent fingerprinting and tracking | Privacy, Chat, Utility | requests, ui-actions |

## What plugins can reach on Phoenix

Phoenix is native Rust and GPUI. There is no DOM, no React and no webpack stores, so Endcord's patches and components
have no counterpart. A plugin works through what the loader hooks:

- gateway events Discord receives (`gateway.on`, and `gateway.intercept` to change, drop or retype them)
- the messages you send and edit (`http.onRequest` on `POST /channels/:id/messages` with the content and sticker IDs,
  and on `PATCH /channels/:id/messages/:id` with the content), text commands (`commands.register`, "/name words") and
  the names of files you send (`gateway.onSend("ATTACHMENT")`)
- your voice state (`gateway.onSend("VOICE_STATE_UPDATE")`), your typing (Silent Typing) and the profiles you open
  (`http.onResponse` on `GET /users/:id/profile`)
- users' fields (`ui.overrideUser`) and pictures (`ui.image`, a stand-in hash Phoenix builds its avatar, banner or badge
  address around, which the media loader's entry swaps for an approved Discord CDN or badge-service URL)
- outside Discord: desktop notifications (`ui.toast`), sounds (`ui.playSound`), the clipboard (`ui.copy`), links
  (`ui.open`), the window title (`ui.setTitle`) and pets (`ui.pet`) on Windows, F-keys held back (`ui.blockKey`), HTTPS requests (`net.fetch`,
  `net.fetchSync`) and the plugin's own buttons in its settings (`actions`)
- the message context menu (`ui.contextMenu("message", { label, channels? }, handler)`) on builds with the native menu
  hook. An optional list of channel IDs scopes the item; an unavailable surface returns `null`. The old
  `ui.messageMenu(label, handler)` still works. Other native menu surfaces aren't hooked yet.
- read-only observed metadata (`ctx.state`) for guilds, channels, public users, members, roles, relationships, presence and voice.

What changes, plugin by plugin, is where Endcord draws into Discord's views: a menu entry, a button, a tooltip, a box
under a message. On Phoenix that becomes a setting, a settings button, a notification, or a small `-#` line in the
message itself.

## Optional fields

Besides `name`, `description`, `authors` and `permissions`, a plugin may declare:

- `minEndcord: "0.2.0"`: the oldest Endcord it runs on. An older one lists it and says why it won't start.
- `platforms: ["windows"]`: where it runs. Left out, it runs everywhere. Most plugins need Discord's hooks, which
  Windows and Linux have today.
- `conflicts: ["other-id"]`: plugins that change the same thing in a way that doesn't combine. Turning this one on
  turns those off, and the Plugins page says so.
- `warning: "..."`: shown on its card and page when it can surprise someone.
- `networkHosts: ["api.example.com"]`: exact external HTTPS hosts to review with the `net` permission.

At runtime `ctx.platform` is `windows`, `linux`, `macos`, `android` or `ios`, `ctx.endcordVersion` is the running
Endcord's version, and `ctx.language` is the language Endcord's pages are in (`en`, `tr`, `ru`, `es` or `fr`).

## Permissions

A plugin lists in `definePlugin({ permissions: [...] })` what it reaches beyond its own settings and storage. A call it
didn't declare throws an error naming the permission, and its settings on the Plugins page show a line for each.

| Permission | Shown as | Covers |
|---|---|---|
| `gateway-read` | Can observe gateway events | `gateway.on` |
| `gateway-write` | Can intercept and change supported gateway events | `gateway.intercept`, `gateway.onSend` |
| `ui-actions` | Can register commands and menus, show notifications or change UI | `commands.register`, `ui.toast`, title, held keys, pets, settings actions, message menus and sound playback |
| `gateway` | Legacy combined capability (API version 1 only) | Both gateway capabilities |
| `state` | Can read observed Discord metadata | `state.get`, `state.list`, `state.info` |
| `requests` | Can inspect and modify the listed hooked Discord requests | `http.onRequest`, `http.onResponse` |
| `discord-api` | Can access the Endcord profiles channel with explicit consent | `discord.request` (built-in Custom Profile only) |
| `net` | Can use its reviewed HTTPS hosts | `net.fetch`, `net.fetchSync`, `ui.playSound` (it downloads the sound) |
| `users` | Can change how users and profiles look | `ui.overrideUser`, `ui.image` |
| `clipboard` | Can put text on your clipboard | `ui.copy` |
| `open` | Can open links in your browser | `ui.open` |

New plugins should declare `apiVersion: 2` and exactly the permissions they use. The shipped plugins use version 2.
Settings, storage, the log, timers, `discord.me` and `discord.currentChannel` still need none. Version 1 modules retain
their combined gateway and implicit UI capabilities for compatibility; they still require source and permission review.
`ui.playSound` needs both `net` and `ui-actions` in version 2. Rewriting a message you send needs `requests`.
The plugin's own settings pages can use a bounded [declarative layout](PLUGIN-UI.md); this does not add Discord UI slots.

## Client state

The `state` permission gives a best-effort snapshot of metadata the gateway has delivered since the current READY.
It is not a query into Discord's SQLite cache or message history and does not infer a selected channel. Records are
copies: changing them in JS does not change Discord. Besides guilds, channels, public users, relationships, presence and
voice, it tracks guild members and roles (with `roles`, `nick`, `color`, `position` and similar layout metadata; message
content, topics, permission bitfields and account fields are not included). For example:

```js
const channel = ctx.state.get("channel", channelId);
if (channel?.guild_id) {
    const guild = ctx.state.get("guild", channel.guild_id);
    const page = ctx.state.list("channel", { guildId: channel.guild_id, limit: 50 });
    const roles = ctx.state.list("role", { guildId: channel.guild_id, limit: 50 });
    const member = ctx.state.get("member", `${channel.guild_id}:${userId}`);
}
```

List results contain `entries` and `next`; pass `next` as `after` for the next page. `info()` reports observed counts
and truncated tables. Presence and voice keys are `guildId:userId` (`@me:userId` without a guild); member and role keys
are `guildId:userId` and `guildId:roleId`. A new READY resets state; RESUMED does not. Missing records can mean the
client has not observed them yet.

## External network hosts

A third-party plugin can declare `permissions: ["net"]` and `networkHosts: ["api.example.com"]`. Review the source hash
first, then the permission and host list. Changing source or declarations invalidates the grant. Host names must be
exact lowercase DNS names, without wildcards, URLs or IP literals. The client refuses private addresses, redirects and
credential-bearing headers. The authenticated Discord endpoint and native media limits do not change.

## Settings pages

Give settings a `page: "advanced"` and optional `section: "Group"` to put them on that plugin's own settings tab.
A button with `opens: "advanced"` opens a declared page; otherwise the Plugins page supplies navigation. Tabs keep
uncommitted drafts until Save. `saves: true` saves before the plugin's action runs. `multiline` supports 20 lines and
2000 characters (Shift+Enter adds a line); `password` masks the field but is not a credential vault.

## Image bytes

`ctx.media.decodePng`, `decodeJpeg`, `decodeWebp` and `decodeGif` produce `{ width, height, rgba }`;
`encodePng` and `encodeGif` return a `Uint8Array`. Static images only, up to 512 × 512 pixels and 2 MiB encoded data.
`fillRect` and `drawText` return a painted copy; text is printable ASCII in a bounded bitmap font. GIF encoding uses
a bounded palette and binary transparency. The bridge limits codec calls per plugin. These functions
handle bytes already owned by the plugin and do not read files, open URLs or draw native widgets.

For typed plugins see [PLUGIN-SDK.md](PLUGIN-SDK.md).

## Changes from Endcord's versions

### CustomProfile

CustomProfile uses Endcord's data model, badge order, Nitro rules and sharing format, so profiles go both ways between
Phoenix and the Electron build.

- The editor is the Custom Profile row (a pencil) in Endcord's settings group, shown while CustomProfile is on. Its
  sections are names, pictures, profile colours, decorations and effects, the display name's style, badges (each with
  a Discord icon) and the account. "Open Custom Profile" and "Share with other Endcord users" are in the plugin's
  settings too. Endcord's pencil in Discord's header bar has no counterpart, since Phoenix draws that bar itself.
- Changes wait for Save or Discard, as in Endcord's window. A saved profile shows from then on without a restart, in
  every profile Discord opens and every user it loads. Anything Discord already had loaded, like your name in the corner
  or a profile open since before, updates once Discord loads it again. A restart refreshes everything at once.
- Each colour opens a picker with a square of shades of one hue, a hue bar, an eyedropper, the colour's numbers as RGB,
  HSL or hex, and 24 colours to pick with one click. The eyedropper takes the colour under the mouse at the next click
  anywhere in Discord, and Escape puts it away.
- Decorations, profile effects, nameplates and frames are picked by name from Discord's shop, as Endcord's window lists
  them: 711 decorations, 376 profile effects, 294 nameplates and 84 frames, as the shop listed them on 2026-12-09. Each
  list has a search. Endcord reads the shop live, but Phoenix gives plugins no way to, so newer items aren't listed.
  Frames are shared with Endcord's Electron users, but Phoenix doesn't draw them from Endcord yet.
- The display name style has Discord's twelve fonts and eight effects by name, and two colours.
- Custom badges, when set, replace the account's own Discord badges, for you and in others' shared profiles, as in
  Endcord. Badges other plugins add (GlobalBadges) come after them.
- A shared profile changes others' username. The display name changes only for you, as in Endcord.
- Member Since (Account section) shows on your profile and, for shared profiles, on theirs. Phoenix works that date
  out from the account id, so the loader swaps it in where Phoenix formats it (`member_since.rs`). A profile that was
  already open shows it the next time it opens.
- Native picture URLs are restricted to the approved Discord CDN and badge-service hosts. Shared profile pictures must
  be on Discord's CDN.
- Presets and other accounts' profiles aren't available on Phoenix.
- Sharing uses Endcord's own format, `ecp1 ` followed by the profile as JSON, which every Endcord version reads.
  "Share with other Endcord users" saves and posts the message in #profiles for you; if posting fails it copies the
  message instead, and `/shareprofile` still sends it in the channel you type it in. A save tells you whether your
  profile changed since you last shared it, and you're warned once, as in Endcord, when you aren't in the Endcord
  server. Reading #profiles and the mirror retries after a 429 or server error with the API's `retry_after`.
- Other people's profiles are off by default. Allow Discord API for profiles explicitly before requesting #profiles
  as your signed-in account. When enabled, the channel is read in pages and refreshed. The optional GitHub mirror is
  blank by default and only raw.githubusercontent.com is accepted; profiles are kept locally between starts.

### The others

- AnonymiseFileNames renames every file while it's on, since Phoenix's upload bar has no per-file button. The name it
  changes is the one in the message Phoenix sends, which is the name everyone sees.
- AntiSnitch alerts about the people you list. Endcord's version ships its own list of thousands of accounts, and that
  list isn't copied.
- BlurNSFW marks files in age-restricted channels as spoilers, so Phoenix hides them until clicked rather than blurring
  them until hovered. The blur amount has no counterpart.
- BypassStatus, MessageNotifier, KeywordNotify, WhosWatching and WebcamStartNotifier use desktop notifications. The
  lists Endcord fills from right-click menus are settings (comma-separated ids). WhosWatching's button also copies its
  list.
- CustomCommands refuses a tag called `tags`. A tag named like another plugin's command (BoldText's `/bold`) only runs
  while that plugin is off, since plugins answer commands in the order of their ids.
- CustomCommands makes, lists and deletes tags with `/tags create`, `/tags list` and `/tags delete`, held back from the
  chat, since Phoenix has no window to make them in. Answers are notifications, and there's no "only you" option.
- Legacy Message Obfuscation (`encrypted-message`) can obscure outgoing messages and decode the older Endcord format.
  This is a deterministic format without a secret key; anyone can reverse it. It is not encryption and must not be used
  for confidential content. Your own messages show the decoded text in a card, keeping the original encoded body in
  the edit box. The existing wire format and plugin ID are unchanged for backwards compatibility.
- FakeNitro turns stickers you can't use into links and takes their IDs out of the message, then shows those links as
  stickers again for you. When you lack Embed Links in the channel it shows a notification instead of Discord's
  confirmation box, and the "Don't warn" setting turns that off.
- FakeProfileThemes takes the colours as `#rrggbb`, and "Copy 3y3" is a settings button.
- GlobalBadges shows badges in profiles. There is no "see all" window. Icons from unapproved HTTPS hosts are not loaded.
  The refresh interval is 15 to 1440 minutes (default 30). Overlapping refreshes are combined; failed or invalid
  replies retain the previous list and retry after one minute, doubling up to the configured interval.
- KeywordNotify keeps its local match log for seven days by default. Setting retention to zero deletes and disables the
  log without stopping notifications. Expired entries are removed at start, when retention changes, hourly and before copying.
- HopOn, MessageNotifier, AntiSnitch, Moyai and PingNotifications treat the channel you last typed in as the channel
  you're in. Moyai has no "even when unfocused" switch, since plugins can't tell whether Discord's window has focus.
- Copy IDs, Channel Details, ServerInfo and WordCount appear in the message menu on builds with the native menu hook.
  ServerInfo uses only reported server metadata, not the original server popout or fetched member lists. WordCount keeps
  up to 1024 recent observed counts and no message text; it counts whitespace-separated words and Unicode code points,
  not graphemes. Older messages may be unavailable, since there is no history hook.
- UnitConverter uses `/convert 10 km to mi` (or `/convert 10 km` for its usual counterpart) and shows a local
  notification. DecodeBase64 uses `/decodebase64 <encoded text>` to copy valid UTF-8 text without posting the result.
  Use these commands only while the plugins are enabled and the message-send hook is available; avoid putting secrets
  in the chat box. Neither needs a network.
- Client-Side Block keeps the server filters, hides messages and typing from the users you list, and removes replies to
  hidden messages. Endcord also hides blocked Discord users, voice channels with hidden users and role headers, which
  Phoenix doesn't expose yet. It doesn't hide reactions or voice states.
- Silent Message replaces Endcord's chat-bar toggle with `/silent words`, which sends the `@silent` prefix. There is no
  remembered toggle between channels.
- Sticker Blocker takes a comma-separated ID list in its settings instead of Endcord's right-click menu, and strips the
  stickers out of the message before Discord draws it.
- Message Logger shows deleted messages in red by default, on Windows and Linux builds where its native colour hook is
  found, or marked, or crossed out. Elsewhere red falls back to a `-# (deleted)` label so the original markdown stays intact.
  Its settings have a Clear saved history action for the on-disk copy. Its two message-menu commands sit in the menu on
  Windows and Linux, and they wait for Discord to accept the frame before they touch the saved history. Your own messages
  are logged too. A message you delete comes back as a message, because
  Phoenix takes it off the screen before Discord says it was deleted. Earlier versions of your own edits go in a small
  card under the message, so the text Discord puts in the edit box stays yours.
- MoreCommands' "uwuify every message" leaves commands, links, mentions and custom emoji alone, so a command another
  plugin holds back (/remindme, /tags) still reaches it. Endcord's version uwuified those too.
- MoreCommands keeps the commands that make text to send. /wordcount, /countdown, /ping and /echo answer only you,
  and /nekos, /anime-boys, /randomanimal, /gifroulette, /friendcloud and /imgtogif fetch or draw pictures, which a text
  command on Phoenix can't do in time. /transform and the setting that uwuifies all of Discord's text are left out too.
- NoDMWhileStreaming makes DMs arrive silent while you stream, and a notification counts them afterwards. Phoenix's DM
  list isn't changed.
- NoF1 holds F1 back from Discord's window (Phoenix binds it to `TOGGLE_HELP`).
- PingNotifications reads mutes from what Discord sends at start and as you change them, and a click on its
  notification doesn't open the message.
- PolishWording fixes messages you send and edit. It leaves links, mentions and custom emoji as typed, and doesn't turn
  "ill", "shed", "wed", "hed" or "wont" into contractions, which Endcord's version did.
- RemindMe answers with desktop notifications, since Phoenix can't show a message only you see. The command is held
  back the way SecretGuard holds a message. Reminders that came due while Discord was closed show once at the next
  start, as in Endcord.
- SecretGuard holds back only the text of a message. Phoenix sends a message's files whatever its text, so the files
  still go, and the notice says so.
- SendTimestamps has `/timestamp 2026-12-24 18:00 R` in place of the picker button, and turns a time in backticks
  into a timestamp.
- ShowMeYourName works in server messages only. It changes each message's server nickname, so the member list shows it
  too.
- SuspiciousLinks and ToneIndicators write into a message as it arrives (a `-#` line, or "/j (Joking)"), but not into
  your own, whose text Discord puts in the edit box.
- TextReplace rules are lines of "find => replace (=> only if includes)", split by " ;; ", or Endcord's rule list as
  JSON.
- Title sets the whole window title on Windows. Linux Phoenix has no window-title hook yet, so the setting stays inactive
  there.
- Oneko draws its pets in click-through overlapping windows, so it is active on Windows only for now.
- Translate uses Google Translate's keyless web endpoint only, so no API key lives in the repository. DeepL and Kagi want credentials in request headers, which plugins can't send.
  Translating your messages before sending makes the send wait for the translation (up to about 3 s). "Translate last message" shows the last
  message in your channel translated, in a notification and on the clipboard.
- VoiceJoinMessages tells you in a desktop notification, where Endcord writes a line only you see into the friend's
  DM. The setting that made those lines silent goes with them. Without Discord's permission data it can't tell which
  private channels you see, so it skips channels hidden from @everyone rather than name one you can't.
- ZeroWidthSanitizer cleans messages you send and edit, with separate switches for each, and keeps a zero-width joiner
  between two emoji since it makes them one, as in a family or a flag.

### All plugins

- CustomProfile, FakeNitro, FakeProfileThemes, NoProfileThemes and GlobalBadges change users and profiles as Discord
  loads them, so they declare `restartNeeded`. Turning one on or off shows a "Restart required" card at the top of the
  Plugins page, as in Endcord. CustomProfile's own changes need no restart once saved.
- Messages Discord loads from history (scrolling up, opening a channel) come through a request whose answer isn't
  hooked, so plugins that change incoming messages reach live messages only. New messages and edits go through
  `http.onRequest`; an edit's content can be changed, though returning false leaves the edit unchanged. Arbitrary REST
  routes are not intercepted.

## Not ported

- FakeDM puts made-up messages into a DM. On Phoenix that means injecting gateway events Discord never sent. That
  research was stopped, so FakeDM isn't included.
- ValidUser looks unknown mentioned users up through Discord's API as your account. It hasn't been ported; the
  profiles-channel API permission does not allow that lookup.
- TypingIndicator draws a typing mark next to channels and DMs in the sidebar, which Phoenix draws itself. There is no
  place to put it.
- PlatformIndicators, ViewIcons and SmoothType draw into Discord's own views (names, avatars, menus, the text box).
- PerformanceMode and ThemeLibrary work on Discord's web stores and stylesheets, which Phoenix doesn't have.
- FakeDeafen makes others believe you can't hear them while you can. It isn't included.
- NoNitroUpsell works through Discord's premium-type override. It isn't included.
- Anything else of Endcord's that is a button, panel, menu or style inside Discord's views, which is most of its
  plugins.

## Tests

- `crates/loader/tests/builtins.rs` loads and starts every built-in against `StandIn`, runs a busy session of gateway
  events, and fails if any plugin logs an error. It also checks the catalogue, every plugin's settings page, and that
  each plugin declares exactly the permissions its code calls.
- `crates/loader/tests/plugins_incoming.rs`, `plugins_messages.rs` and `plugins_more.rs` test each plugin's behaviour
  with payloads shaped like Discord's: filters, pings, notifications, commands, outgoing text, profiles, pictures, file
  names, translation, and encryption against vectors made by Endcord's own EncryptedMessage.
- `crates/loader/tests/settings_map.rs` (ignored by default, run it with `--ignored`) checks on the installed build that
  every hooked function is found by its shape: the message, voice state, profile, attachment and media loader sites.

To try the newest ports in a live Discord, turn each on, then:

- RemindMe: send `/remindme 1 m stretch`. Nothing is sent, a notification confirms it, and another says "Reminder:
  stretch" a minute later. Quit Discord before it's due and the reminder shows at the next start.
- CustomCommands: send `/tags create hi Hello {{name=there}}!`, then `/hi` and `/hi Ada`. `/tags list` and
  `/tags delete hi` answer with notifications and send nothing.
- MoreCommands: `/flipcoin`, `/morse sos`, `/smug fine`. With "Make every single message uwuified" on, every message
  you send is uwuified.
- Moyai: type in a channel, then have someone send 🗿 there. One boom per 🗿, up to ten.
- PingNotifications: have someone @mention you in a channel you haven't typed in. Mute that channel and it stops.
- PolishWording: send "dont do that". It goes out as "don't do that".
- VoiceJoinMessages: have a friend join a voice channel you can see. A notification names it and who else is there.
