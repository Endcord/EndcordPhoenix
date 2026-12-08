# Plugin catalogue

The 6 built-in plugins, written for Endcord Phoenix and embedded in `endcord.dll`. Every one of them works on the
gateway events and local storage the engine already has: nothing here needs Discord's HTTP layer, a token, or a
patched client. Settings are per plugin and live in `settings/<id>.json`; data a plugin keeps is in `storage/`.

`popular` marks the most-asked-for ones. They are turned on in Discord: User Settings → Plugins.

| Plugin | Id | What it does | Tags |
|---|---|---|---|
| Clear URLs | `clear-urls` | Removes tracking parameters from links in messages you see, including link previews. | popular |
| Hide Typing | `hide-typing` | Stops showing who is typing, everywhere or only in servers or DMs. | popular |
| Message Logger | `message-logger` | Keeps messages others delete on screen, marked as deleted, and shows what edited messages said before. | popular |
| Relationship Notifier | `relationship-notifier` | Notifies you about friend requests, new friends, removed friends, and blocks. | popular |
| Streamer Shield | `streamer-shield` | Hides incoming messages while you are screen sharing, so a private DM cannot appear on stream. |  |
| Suspicious Links | `suspicious-links` | Marks or blocks links that use punycode, raw IP addresses, shorteners, or a lookalike Discord domain. |  |

Plugins that rewrite Discord's own scripts, read its module graph, or change outgoing requests are not in this
list. The client has no JavaScript or CSS to rewrite, and the request hook is not wired up yet.

## Tests

`crates/loader/tests/builtins.rs` loads and starts every built-in against `StandIn`, then runs a busy session — READY,
guild, channel, message, reaction, typing, presence, member, role, ban, invite, voice, relationship, call and delete
events — and fails if any plugin logs an error. The individual behaviour tests cover message logging, edits, typing
and URL cleaning.
