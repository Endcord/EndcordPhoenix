# Plugin catalogue

The 6 built-in plugins, written for Endcord Phoenix and embedded in `endcord.dll`. They work on the gateway events
and local storage the engine has, and Hide Typing on the one request routed through the plugins so far (`POST
/channels/:id/typing`, see below): none needs a token or a patched client. Settings are per plugin and live in
`settings/<id>.json`; data a plugin keeps is in `storage/`.

`popular` marks the most-asked-for ones. They are turned on in Discord: User Settings → Plugins.

| Plugin | Id | What it does | Tags |
|---|---|---|---|
| Clear URLs | `clear-urls` | Removes tracking parameters from links in messages you see, including link previews. |  |
| Hide Typing | `hide-typing` | Others don't see you typing; can hide when others type, too. | popular |
| Message Logger | `message-logger` | Keeps deleted messages on screen, marked "(deleted)" (or crossed out), and shows what edited messages said before, each earlier version above the text marked "(edited)". | popular |
| Relationship Notifier | `relationship-notifier` | Notifies you about friend requests, new friends, removed friends, and blocks. | popular |
| Streamer Shield | `streamer-shield` | Hides incoming messages while you are screen sharing, so a private DM cannot appear on stream. |  |
| Suspicious Links | `suspicious-links` | Marks or blocks links that use punycode, raw IP addresses, shorteners, or a lookalike Discord domain. |  |

Plugins that rewrite Discord's own scripts, read its module graph, or change outgoing requests are not in this
list. The client has no JavaScript or CSS to rewrite, and of Discord's requests only "typing" goes through the plugins
so far.

## Hide Typing

It blocks `POST /channels/:id/typing` with `ctx.http.onRequest(…, () => false)`. The loader asks the plugins about that
request from the function Phoenix's `typing` command calls in `client/src\ops\typing.rs` (found by that shape, cached
per build), and skips the function when they block it: nothing is sent and no typing state is kept. The answer for a
channel is reused for two seconds, and Discord's UI waits at most 100 ms for it.

## Message Logger

Built on the logic of Endcord's Message Logger, within what a native client allows: Discord draws the messages, so the
marks are part of the text, as Discord's small grey `-#` lines.

- **Deleted:** the message stays with "(deleted)" under it, or crossed out line by line (a message with a code block
  isn't crossed out). Attachments and embeds stay. A bulk delete keeps the messages it knows; a lone one is marked.
- **Edited:** each earlier version, one line each, above the text, marked "(edited)"; up to 10. An update that carries
  the same text keeps them showing.
- **Left alone:** messages it never saw arrive, messages only you can see, bots and your own messages when asked, and
  always your own edits (Discord would put the marks into the edit box).
- The last 200 deleted messages are kept in its storage, with their earlier versions.

## Tests

`crates/loader/tests/builtins.rs` loads and starts every built-in against `StandIn`, then runs a busy session — READY,
guild, channel, message, reaction, typing, presence, member, role, ban, invite, voice, relationship, call and delete
events — and fails if any plugin logs an error. The individual behaviour tests cover message logging, edits, typing
and URL cleaning.
