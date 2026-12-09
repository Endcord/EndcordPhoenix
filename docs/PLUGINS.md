# Plugin catalogue

The 60 built-in plugins, Endcord's (Electron) plugins rewritten for Endcord Phoenix and embedded in
`endcord.dll`. Each keeps the logic, settings and texts of Endcord's version (`Endcord-main2`), with the changes Phoenix
needs listed below. None needs a token or a patched client. Settings are per plugin and live in `settings/<id>.json`;
data a plugin keeps is in `storage/`. They are turned on in Discord: User Settings → Plugins.

`popular` marks Endcord's popular plugins that Phoenix can run.

| Plugin | Id | What it does (Endcord's description) | Tags |
|---|---|---|---|
| AnonymiseFileNames | `anonymise-file-names` | Anonymise uploaded file names | Privacy, Utility |
| AntiSnitch | `anti-snitch` | Alerts you with a sound and toast whenever selected users start typing in your current channel. | Privacy, Utility |
| AtSomeone | `at-someone` | Mention a random member of the channel | Chat, Fun |
| AutoVaporwave | `auto-vaporwave` | Turn every message you send into fullwidth text automatically. | Fun, Chat |
| BlockKeywords | `block-keywords` | Blocks messages containing specific user-defined keywords, as if the user sending them was blocked. | Appearance, Customisation, Privacy |
| BlurNSFW | `blur-nsfw` | Blur attachments in NSFW channels until hovered | Privacy, Appearance |
| BoldText | `bold-text` | /bold turns your message into unicode bold (works where markdown can't). | Commands, Fun |
| BypassStatus | `bypass-status` | Still get notifications from specific sources when in do not disturb mode. | Notifications, Utility |
| Calculator | `calculator` | /calc does quick maths right in the chat box. | Commands, Utility |
| ClapText | `clap-text` | Adds /clap to 👏 put 👏 claps 👏 between 👏 your 👏 words. | Commands, Fun |
| ClearURLs | `clear-urls` | Automatically removes tracking elements from URLs you send | Privacy, Utility |
| ColorText | `color-text` | /color writes your message in color, using the colored code blocks Discord can show. | Chat, Commands, Fun |
| CustomProfile | `custom-profile` | Visually customize your Discord profile (username, PFP, banner, badges, bio...). Other Endcord users see it too. | popular, Customisation, Appearance |
| EmbeddedURLs | `embedded-urls` | Turns plain social links into embeddable URLs so posts and videos are fully viewable in Discord instead of forcing users to open the external site. | Chat, Utility |
| EncryptedMessage | `encrypted-message` | Encrypts your messages with 400 unique techniques (0–399). Only those who know the key can decrypt. | Privacy, Chat |
| FakeMute | `fake-mute` | Appear muted to others in voice channels while keeping your microphone active. Toggle from the plugin's settings. | popular, Voice, Utility |
| FakeNitro | `fake-nitro` | Allows you to send fake emojis/stickers, use nitro themes, and stream in nitro quality | popular, Emotes, Customisation |
| FakeProfileThemes | `fake-profile-themes` | Allows profile theming by hiding the colors in your bio thanks to invisible 3y3 encoding | Appearance, Customisation |
| GlobalBadges | `global-badges` | Adds global badges from other client mods | Appearance |
| GoogleThat | `google-that` | Adds a command to send a internet search link | Commands, Utility |
| Hide Endcord | `hide-endcord` | Press F8 to hide or bring back Endcord's settings and buttons. Plugins keep working, and badges stay. | popular |
| HopOn | `hop-on` | Hop on! Opens a configurable URL when a message matches a custom regex in the current channel. | Fun |
| ID Translater | `id-translater` | Automatically translates Discord IDs to clickable @ mentions or # references | Chat, Utility |
| iLoveSpam | `i-love-spam` | Do not hide messages from 'likely spammers' | Utility, Chat |
| KeywordNotify | `keyword-notify` | Sends a notification if a given message matches certain keywords or regexes | Notifications, Chat |
| LeetText | `leet-text` | /leet rewrites your message in 1337 5p34k. | Commands, Fun |
| Message Logger | `message-logger` | Keeps deleted messages on screen and shows what edited messages said before. | popular, Chat, Utility |
| MessageNotifier | `message-notifier` | Get toasts for when chosen users send a message | Chat, Notifications |
| NoBlockedMessages | `no-blocked-messages` | Hides all blocked/ignored messages from chat completely | Accessibility, Chat |
| NoDMWhileStreaming | `no-dm-while-streaming` | Hides DM and Group DM notifications while you are streaming | Privacy, Notifications |
| NoF1 | `no-f1` | Disables F1 help bind. | Utility |
| NoProfileThemes | `no-profile-themes` | Completely removes Nitro profile themes from everyone but yourself | Appearance |
| NormalizeMessageLinks | `normalize-message-links` | Strip canary/ptb from message links | Chat |
| oneko | `oneko` | The Endcord panda follows your mouse. A cat and a puppy can join it from the settings | popular, Fun, Appearance |
| OnePingPerDM | `one-ping-per-dm` | If unread messages are sent by a user in DMs multiple times, you'll only receive one audio ping. Read the messages to reset the limit | Notifications, Customisation |
| Relationship Notifier | `relationship-notifier` | Notifies you when a friend, group chat, or server removes you. | popular, Friends, Notifications |
| ReplyPingControl | `reply-ping-control` | Control whether to always or never get pinged on message replies, with whitelist and blacklist features | Chat, Notifications |
| ReverseText | `reverse-text` | /reverse flips your message backwards. | Commands, Fun |
| SecretGuard | `secret-guard` | Stops a message that looks like it has a token, key, password or card number in it. Send it again to send it anyway. | Privacy, Chat |
| SendTimestamps | `send-timestamps` | Sends timestamps that show in everyone's own time zone, from a button in the chat box or by typing a shortcut. | Chat, Commands |
| ShipCalc | `ship-calc` | /ship rates the love between two people. | Commands, Fun |
| ShowMeYourName | `show-me-your-name` | Display usernames next to nicks, or no nicks at all | Appearance, Customisation |
| Signature | `signature` | Automated fingerprint/end text | Appearance, Chat |
| SilenceUsers | `silence-users` | Silences @mention pings and server badge counts from specific users. Regular messages and DMs are untouched. | Notifications |
| Silent Typing | `silent-typing` | Hide that you are typing | popular, Chat, Privacy |
| SilentEdit | `silent-edit` | Hides the '(edited)' label on your own edited messages. The message stays: nothing is deleted or resent. | Chat, Utility |
| SpaceOut | `space-out` | /spaceout p u t s   s p a c e s   between every letter. | Commands, Fun |
| Starify | `starify` | Adds /starify to wrap your message in sparkles ｡ﾟ☆. | Commands, Fun |
| Streamer Shield | `streamer-shield` | Hides incoming messages while you are screen sharing, so a private DM cannot appear on stream. | Privacy, Utility |
| SuspiciousLinks | `suspicious-links` | Warns you under a message when a link in it only pretends to be a site like Discord or Steam: look-alike names, letters from other alphabets and links that hide where they go. Nothing is looked up online. | Privacy, Chat |
| TextReplace | `text-replace` | Replace text in your messages. You can find pre-made rules in the #textreplace-rules channel in Endcord's Server | Chat, Customisation, Utility |
| Title | `title` | Replaces the window title prefix | Customisation |
| ToneIndicators | `tone-indicators` | Show tooltips for tone indicators like /srs, /gen, etc. in sent messages. | Chat, Utility |
| Translate | `translate` | Translate messages with Google Translate, DeepL or Kagi. | Chat, Utility |
| Unindent | `unindent` | Trims leading indentation from codeblocks | Chat, Utility |
| VibeCheck | `vibe-check` | Adds /vibe to drop a random vaporwave mood into chat. | Commands, Fun |
| WebcamStartNotifier | `webcam-start-notifier` | Plays a sound when someone enables/disables their camera in a voice channel | Voice, Notifications |
| WhosWatching | `whos-watching` | See who is watching your stream | Activity |
| WriteUpperCase | `write-upper-case` | Changes the first Letter of each Sentence in Message Inputs to Uppercase | Appearance, Customisation, Chat |
| ZeroWidthSanitizer | `zero-width-sanitizer` | Removes invisible zero-width characters from messages to prevent fingerprinting and tracking | Privacy, Chat, Utility |

## What plugins can reach on Phoenix

Phoenix is native (Rust, GPUI): there is no DOM, no React, no webpack stores, so Endcord's patches and components have no
counterpart. A plugin works through what the loader hooks:

- **Gateway events** Discord receives (`gateway.on`, `gateway.intercept` to change, drop or retype them).
- **Messages you send** (`http.onRequest` on `POST /channels/:id/messages`, the content), text commands
  (`commands.register`, "/name words"), and **file names** (`gateway.onSend("ATTACHMENT")`).
- **Your voice state** (`gateway.onSend("VOICE_STATE_UPDATE")`), **typing** (Silent Typing) and **profiles** you open
  (`http.onResponse` on `GET /users/:id/profile`).
- **Users' fields** (`ui.overrideUser`) and **pictures** (`ui.image`: a stand-in hash Phoenix builds its avatar, banner
  or badge address around; the media loader's entry swaps in the picture).
- **Outside Discord:** Windows notifications (`ui.toast`), sounds (`ui.playSound`), the clipboard (`ui.copy`), links
  (`ui.open`), the window title (`ui.setTitle`), F-keys held back (`ui.blockKey`), pets, HTTPS requests (`net.fetch`,
  `net.fetchSync`) and the plugin's own buttons in its settings (`actions`).

What changes, plugin by plugin, is where Endcord draws into Discord's views: a menu entry, a button, a tooltip, a box
under a message. On Phoenix that part becomes a setting, a settings button, a notification, or a small `-#` line in the
message itself.

## Changes from Endcord's versions

- **AnonymiseFileNames:** every file is renamed while the switch is on (no per-file button in Phoenix's upload bar).
  The name changed is the one in the message Phoenix sends, which is the name everyone sees.
- **AntiSnitch:** alerts about the people you list. Endcord's version ships its own list of thousands of accounts; that
  list isn't copied.
- **BlurNSFW:** files in age-restricted channels arrive marked as spoilers, so Phoenix hides them until clicked (not a
  blur until hovered; the blur amount has no counterpart).
- **BypassStatus, MessageNotifier, KeywordNotify, WhosWatching, WebcamStartNotifier:** Windows notifications. The lists
  Endcord fills from right-click menus are settings (comma-separated ids). WhosWatching's list is also copied by its
  button.
- **CustomProfile:** Endcord's data model, badge order, Nitro rules and sharing format, so profiles go both ways
  between Phoenix and Electron.
  - **Editor.** A "Custom Profile" row (a pencil) in Endcord's settings group holds the editor while CustomProfile is
    on, by section: names, pictures, profile colours, decorations and effects, the display name's style, badges (each
    with a Discord icon) and the account. "Open Custom Profile" is in the plugin's settings too, as in Endcord.
    Endcord's pencil in Discord's header bar has no counterpart: Phoenix draws that bar itself.
  - **Save.** As in Endcord's window, changes wait for **Save** (or **Discard**). A saved profile shows from then on,
    no restart needed: in every profile Discord opens and every user it loads. What it already had loaded (your name in
    the corner, a profile open since before) shows it once Discord loads it again; a restart refreshes everything at
    once.
  - **Colours.** Each colour opens a picker: a square of shades of one hue, a hue bar, an eyedropper (the next click
    anywhere in Discord takes the colour under the mouse; Escape puts it away), the colour's numbers as RGB, HSL or hex,
    and 24 colours to pick with one click.
  - **Decorations, effects, nameplates, frames.** Picked by name from Discord's shop, as Endcord's window lists them:
    711 decorations, 376 profile effects, 294 nameplates and 84 frames, as the shop listed them on 2026-12-09. Each list
    has a search. Endcord reads the shop live; Phoenix gives plugins no way to, so items newer than that aren't listed.
    Frames are shared with Endcord's Electron users, but Phoenix doesn't draw them from Endcord yet.
  - **Display name style.** Discord's twelve fonts and eight effects by name, and two colours.
  - **Badges.** With custom badges set they replace the account's own Discord badges, for you and for others' shared
    profiles, as in Endcord; badges other plugins add (GlobalBadges) stay after them.
  - **Names.** As in Endcord, a shared profile changes others' username; the display name changes only for you.
  - **Pictures.** Yours may be any https picture (only you see one that isn't on Discord's CDN); shared ones must be on
    Discord's CDN, as Endcord shares them.
  - **Not available on Phoenix:** the account creation date (Phoenix reads it from the id; it is still shared),
    presets and other accounts' profiles.
  - **Sharing.** The message is Endcord's own format, `ecp1 ` and the profile as JSON, which every Endcord version
    reads. Endcord posts it to the profiles channel by itself and reads the channel's history; Phoenix gives plugins
    neither (no request as your account, no history), so you send it: **Share** saves and copies the message, or type
    `/shareprofile` in #profiles. A save says whether your profile changed since you last shared it, and you're
    warned once, as Endcord does, when you aren't in the Endcord server.
  - **Others' profiles** come from the profiles mirror, a copy of #profiles that a GitHub Action keeps with a bot
    (`docs/PROFILES-MIRROR.md`), read every ten minutes, and from the channel's messages as Discord delivers them. They
    are kept between starts.
- **EncryptedMessage:** the chat-bar lock is the "Encrypt what I send" switch and the technique a number; an encrypted
  message you receive shows its text under it (Endcord decrypts it from the message menu); your own shows it in a small
  card under it instead, since Discord puts a message's text in the edit box and an edit would send it in the clear.
  The ciphertext matches Endcord's byte for byte, so both versions read each other.
- **FakeProfileThemes:** the colours are typed as `#rrggbb`; "Copy 3y3" is a settings button.
- **GlobalBadges:** badges show in profiles; there is no "see all" window.
- **HopOn, MessageNotifier, AntiSnitch:** "the channel you're in" is the channel you last typed in.
- **NoDMWhileStreaming:** DMs arrive silent while you stream and a notification counts them afterwards; Phoenix's DM list
  isn't changed.
- **NoF1:** F1 is held back from Discord's window (Phoenix binds it to `TOGGLE_HELP`).
- **SendTimestamps:** "/timestamp 2026-12-24 18:00 R" stands in for the picker button.
- **ShowMeYourName:** server messages only (it changes each message's server nickname, so the member list shows it too).
- **SuspiciousLinks, ToneIndicators:** written into the message as it arrives (a `-#` line, or "/j (Joking)"); not into
  your own, whose text Discord puts in the edit box.
- **SecretGuard:** a message held back keeps its files: Phoenix sends a message's files whatever its text, so only the
  text is held back (the notice says so).
- **ZeroWidthSanitizer:** a zero-width joiner between two emoji stays (it makes them one, as in a family or a flag).
- **TextReplace:** rules are lines "find => replace (=> only if includes)", split by " ;; ", or Endcord's rule list as
  JSON.
- **Title:** sets the whole window title.
- **Translate:** Google Translate only (DeepL and Kagi want credentials in request headers, which plugins can't send).
  Auto-Translate makes the send wait for the translation (up to about 3 s); "Translate last message" shows the last
  message in your channel translated, in a notification and on the clipboard.
- **MessageLogger:** deleted messages are red by default (Endcord's "Red text"; Phoenix colours an `ansi` code block),
  or marked, or crossed out. Your own are logged too: a message you delete comes back as a message (Phoenix takes it
  off the screen before Discord says it was deleted), and your own edits' earlier versions go in a small card under
  the message, so the text Discord puts in the edit box stays yours. Endcord's red overlay has no counterpart.
- **Plugins that need a restart** (`restartNeeded`): CustomProfile, FakeNitro, FakeProfileThemes, NoProfileThemes and
  GlobalBadges change users and profiles as Discord loads them; turning them on or off shows a "Restart required" card
  at the top of the Plugins page, as in Endcord. CustomProfile's own changes need none: they show once saved.
- **Messages Discord loads from history** (scrolling up, opening a channel) come through a request whose answer isn't
  hooked, so the plugins that change messages as they arrive reach live messages only.

## Not ported, and why

- **FakeDM** puts made-up messages into a DM. On Phoenix that means injecting gateway events Discord never sent; that
  research was stopped, so FakeDM isn't included.
- **ValidUser** looks unknown mentioned users up through Discord's API as your account. `discord.request` isn't
  available on Phoenix (Endcord doesn't reach Phoenix's HTTP client), `net.fetch` never carries your credentials, and
  Phoenix can't be asked to look a user up.
- **TypingIndicator** draws a typing mark next to channels and DMs in the sidebar, which Phoenix draws itself; there is
  no place to put it.
- **PlatformIndicators, ViewIcons, SmoothType** draw into Discord's own views (names, avatars, menus, the text box).
- **PerformanceMode, ThemeLibrary** work on Discord's web stores and stylesheets, which Phoenix doesn't have.
- **FakeDeafen** makes others believe you can't hear them while you can; it isn't included.
- **NoNitroUpsell** works through Discord's premium-type override; it isn't included.
- Anything else of Endcord's that is a button, panel, menu or style inside Discord's views (most of its 486 plugins).

## Tests

- `crates/loader/tests/builtins.rs` loads and starts every built-in against `StandIn`, then runs a busy session of
  gateway events, and fails if any plugin logs an error; it also checks the catalogue and every plugin's settings page.
- `crates/loader/tests/plugins_incoming.rs`, `plugins_messages.rs` and `plugins_more.rs` test each plugin's behaviour
  with payloads shaped like Discord's: filters, pings, notifications, commands, outgoing text, profiles, pictures, file
  names, translation and encryption (against vectors made by Endcord's own EncryptedMessage).
- `crates/loader/tests/settings_map.rs` (ignored by default; run with `--ignored`) checks on the installed build that
  every hooked function is found by its shape: the message, voice state, profile, attachment and media loader sites.
