# Plugin catalogue

The 8 built-in plugins, written for Endcord Phoenix and embedded in `endcord.dll`. They work on the gateway events,
local storage, timers, notifications and pets the engine has, Silent Typing on the one request routed through the
plugins so far (`POST /channels/:id/typing`, see below), and Relationship Notifier on Endcord's own
`ENDCORD_USER_ACTION` event. None needs a token or a patched client. Settings are per plugin and live in
`settings/<id>.json`; data a plugin keeps is in `storage/`.

`popular` marks Endcord's popular plugins that Phoenix can run. They are turned on in Discord: User Settings → Plugins,
where the tag filter lists the other tags (Endcord's own: Chat, Privacy, Utility…).

| Plugin | Id | What it does | Tags |
|---|---|---|---|
| Clear URLs | `clear-urls` | Removes tracking parameters from links in messages you see, including link previews. |  |
| Hide Endcord | `hide-endcord` | F8 hides Endcord's settings group, F8 again brings it back; plugins keep working. | popular |
| Message Logger | `message-logger` | Keeps deleted messages on screen, marked "(deleted)" (or crossed out), and shows what edited messages said before, each earlier version above the text marked "(edited)". | popular, Chat, Utility |
| oneko | `oneko` | The Endcord panda follows your mouse over Discord's window; a cat (oneko.js) and a puppy can join it. | popular, Fun, Appearance |
| Relationship Notifier | `relationship-notifier` | Notifies you when a friend removes you, a friend request is taken back, or you are removed from a server or a group, also for what happened while Discord was closed. | popular, Friends, Notifications |
| Silent Typing | `silent-typing` | Others don't see that you are typing. | popular, Chat, Privacy |
| Streamer Shield | `streamer-shield` | Hides incoming messages while you are screen sharing, so a private DM cannot appear on stream. |  |
| Suspicious Links | `suspicious-links` | Marks or blocks links that use punycode, raw IP addresses, shorteners, or a lookalike Discord domain. |  |

## Endcord's popular plugins on Phoenix

Endcord's popular list is CustomProfile, PerformanceMode, MessageLogger, HideEndcord, FakeNitro, SmoothType, ViewIcons,
ThemeLibrary, SpotifyLyricsStatus, oneko, PlatformIndicators, RelationshipNotifier, SilentTyping and FakeMute. Five
work the way Endcord's do and are here. The others are made of what Phoenix doesn't have:

- **Drawn into Discord's own views:** PlatformIndicators (icons by names), ViewIcons (menu entries, clickable avatars),
  SmoothType (the text box's caret), CustomProfile (profile fields drawn from Endcord's server). Phoenix draws those
  views itself; Endcord can add its own pages and windows, not parts of Discord's.
- **Discord's web stores and stylesheets:** PerformanceMode (Reduced Motion through `AccessibilityStore`, overrides,
  CSS), ThemeLibrary (CSS themes).
- **Outgoing requests and the voice engine:** FakeNitro rewrites the messages you send, SpotifyLyricsStatus sets your
  status, FakeMute keeps the microphone open behind a mute. Of the requests, only "typing" reaches plugins so far, and
  the voice engine isn't reached at all.

## Silent Typing

It blocks `POST /channels/:id/typing` with `ctx.http.onRequest(…, () => false)` while "Toggle functionality" is on. The
loader asks the plugins about that request from the function Phoenix's `typing` command calls in
`client/src\ops\typing.rs` (found by that shape, cached per build), and skips the function when they block it: nothing
is sent and no typing state is kept. The answer for a channel is reused for two seconds, and Discord's UI waits at most
100 ms for it. It replaces Hide Typing; a config that had Hide Typing on has Silent Typing on.

## Message Logger

Built on the logic of Endcord's Message Logger, within what a native client allows: Discord draws the messages, so the
marks are part of the text, as Discord's small grey `-#` lines.

- **Deleted:** the message stays with "(deleted)" under it, or crossed out line by line (a message with a code block
  isn't crossed out). Attachments and embeds stay. A bulk delete keeps the messages it knows; a lone one is marked.
- **Edited:** each earlier version, one line each, above the text, marked "(edited)"; up to 10. An update that carries
  the same text keeps them showing.
- **Left alone:** messages it never saw arrive, messages only you can see, bots and your own messages when asked, users,
  channels (and their threads) and servers in the ignore lists, and always your own edits (Discord would put the marks
  into the edit box). The lists are comma-separated ids, read as Endcord reads them, and set in
  `settings\message-logger.json`.
- The last 200 deleted messages are kept in its storage, with their earlier versions.

## Relationship Notifier

Endcord's logic: it keeps, per account, the servers and groups you are in and your friends and incoming requests, and
compares them as events arrive and at the next READY ("You are no longer in the server …" for what was lost while
Discord was closed; a server that is down doesn't count). A removal you did yourself isn't told: the loader sends
`ENDCORD_USER_ACTION` when you act on someone, a group or a server (see `crates/loader/src/actions.rs`), where
Endcord's version marks the id it is about to remove. A removal within 5 seconds of your own action counts as yours. A
server's removal waits 3 seconds before it is told, since Phoenix says "You have left the server" once leaving is done.
Notifications are Windows notifications titled "Relationship Notifier". Names come from what Discord sent; they are
kept with the friends list, since Phoenix can't look a user up later. Endcord's "notice at the top of the screen" has
no place in Phoenix.

## oneko

The panda (on by default), the puppy and the cat, each a small window over Discord's that the mouse goes through. They
move as Endcord's do, ten times a second, only while the pointer is over Discord, and hide while Discord is minimised
or in the tray. The panda and the puppy are Endcord's pixel art; the cat is oneko.js's sprite sheet, fetched once from
the commit Endcord uses (through Windows' `curl.exe`) and kept in `cache\oneko.gif`. See `crates/loader/src/pets.rs`.

## Hide Endcord

While it is on, F8 (alone) on Discord's window takes the Endcord Settings group out of the settings list, and F8 again
puts it back where "Where to put the Endcord settings section" says. Discord doesn't see that press. Turning the plugin
off brings the group back.

## Tests

`crates/loader/tests/builtins.rs` loads and starts every built-in against `StandIn`, then runs a busy session — READY,
guild, channel, message, reaction, typing, presence, member, role, ban, invite, voice, relationship, call and delete
events — and fails if any plugin logs an error. The individual behaviour tests cover message logging, edits, typing,
relationship notifications (yours and others', and the offline check), the pets and URL cleaning.
