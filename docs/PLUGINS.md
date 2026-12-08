# Plugin catalogue

The 50 built-in plugins, written for Endcord Phoenix and embedded in `endcord.dll`. Every one of them works on the
gateway events and local storage the engine already has: nothing here needs Discord's HTTP layer, a token, or a
patched client. Settings are per plugin and live in `settings/<id>.json`; data a plugin keeps is in `storage/`.

`popular` marks the 14 most-asked-for plugins. `new` marks the ones added with this release. They are turned on in
Discord: User Settings → Plugins.

## Messages (6)

| Bulk Delete Logger | `bulk-delete-logger` | Records bulk message deletions with the channel and the deleted message ids. |  |
| Edit Tracker | `edit-tracker` | Stores every edit of a message so the earlier text is never lost, and keeps a searchable trail. |  |
| Message Logger | `message-logger` | Keeps messages others delete on screen, marked as deleted, and shows what edited messages said before. | popular |
| Pin Tracker | `pin-tracker` | Keeps a history of channels whose pinned messages changed, with the time of the change. |  |
| Reaction Tracker | `reaction-tracker` | Notifies you about reactions to your messages and keeps a history of who reacted with what. |  |
| Zalgo Cleaner | `zalgo-cleaner` | Tames zalgo text by removing stacked combining marks while keeping ordinary accents. |  |

## Notifications (4)

| DM Notifier | `dm-notifier` | Brings direct messages to your attention with a notification, even while you are in another app. |  |
| Ghost Ping Detector | `ghost-ping` | Reports @mentions and @everyone pings that are deleted or edited out a moment later. | popular |
| Keyword Notifier | `keyword-notifier` | Notifies you when a message contains a word or phrase you care about, and keeps the matches. | popular |
| Mention Notifier | `mention-notifier` | Notifies you when someone mentions you or pings @everyone, and keeps the recent mentions. | popular |

## Social (6)

| Avatar Logger | `avatar-logger` | Notifies you when someone changes their avatar and keeps the previous avatars in a small gallery. |  |
| Call Logger | `call-logger` | Keeps a history of direct-message calls, including when they started, ended, and how long they lasted. |  |
| Friend Online | `friend-online` | Tells you when a friend comes online, goes idle, or switches to Do Not Disturb. | popular |
| Relationship Notifier | `relationship-notifier` | Notifies you about friend requests, new friends, removed friends, and blocks. | popular |
| Status Tracker | `status-tracker` | Remembers friends' custom statuses and tells you when one changes. |  |
| Username Logger | `username-logger` | Notifies you when someone changes their username or display name, and keeps the old one. |  |

## Servers (11)

| Ban Logger | `ban-logger` | Keeps a history of members banned and unbanned in your servers, with the reason when one is given. |  |
| Boost Logger | `boost-logger` | Notifies you when someone boosts a server or a boost ends, with the server's boost level. |  |
| Channel Logger | `channel-logger` | Keeps a history of channels created, deleted, and renamed in your servers. |  |
| Guild Role Logger | `guild-role-logger` | Keeps a history of roles created, deleted, renamed, recoloured, and changed in your servers. |  |
| Invite Logger | `invite-logger` | Keeps a history of invite links created and deleted in your servers. |  |
| Member Counter | `member-counter` | Tracks live member counts for your servers and notes every hundredth member. |  |
| Member Logger | `member-logger` | Keeps a history of who joins and leaves your servers, with the account's age and bot flag. | popular |
| Nickname Logger | `nickname-logger` | Notifies you when someone's server nickname changes, and keeps the previous nickname. |  |
| Role Change Logger | `role-change-logger` | Tells you when a member gains or loses a role, using the role's name instead of its id. |  |
| Thread Logger | `thread-logger` | Keeps a history of threads created and deleted in your servers. |  |
| Voice Logger | `voice-logger` | Keeps a history of voice channel joins, leaves, moves, and screen shares. | popular |

## Privacy (8)

| Attachment Hider | `attachment-hider` | Hides image, video, or file attachments in messages, by kind. |  |
| Clear URLs | `clear-urls` | Removes tracking parameters from links in messages you see, including link previews. | popular |
| Embed Blocker | `embed-blocker` | Removes link previews and rich embeds from messages you see, and can keep image or video previews. |  |
| Hide Typing | `hide-typing` | Stops showing who is typing, everywhere or only in servers or DMs. | popular |
| Secret Guard | `secret-guard` | Redacts tokens, private keys, and card numbers pasted into messages before they are shown. |  |
| Streamer Shield | `streamer-shield` | Hides incoming messages while you are screen sharing, so a private DM cannot appear on stream. |  |
| Suspicious Links | `suspicious-links` | Marks or blocks links that use punycode, raw IP addresses, shorteners, or a lookalike Discord domain. |  |
| Zero-Width Cleaner | `zero-width-cleaner` | Removes zero-width, bidi-control, and other invisible characters from messages you see. |  |

## Filters (7)

| Bot Filter | `bot-filter` | Hides messages from bots, with an allow list for the ones you want to keep. |  |
| Channel Filter | `channel-filter` | Hides messages from chosen channels and threads, or shows only chosen ones. |  |
| Keyword Filter | `keyword-filter` | Hides messages that contain words or patterns you pick. | popular |
| Link Filter | `link-filter` | Hides messages with links, with a separate switch for Discord invites and an allow list of sites. |  |
| Mention Filter | `mention-filter` | Hides messages that ping @everyone or mention more people than you allow. |  |
| Spam Blocker | `spam-blocker` | Drops repeated messages sent in quick succession from the same account. | popular |
| User Filter | `user-filter` | Hides messages from chosen accounts, or shows only chosen accounts. |  |

## Data (7)

| Activity Heatmap | `activity-heatmap` | Builds a local day-by-hour heatmap from the messages you receive. | new |
| Emoji Library | `emoji-library` | Collects the custom emojis you see in messages and reactions into a searchable gallery. | popular |
| Gateway Inspector | `gateway-inspector` | Counts the gateway events your client receives, by name, in its data file in Endcord's folder. | new |
| Message Search | `message-search` | Keeps a local index of the messages you receive, in its data file in Endcord's folder. | new |
| Message Stats | `message-stats` | Counts messages by day, channel, and author, in its data file in Endcord's folder. | popular |
| Server Directory | `server-directory` | Builds a local directory of your servers and channels from the guild data the client loads. |  |
| Word Frequency | `word-frequency` | Counts the words people use most, with links, mentions, and common filler left out. | new |

## Utility ()

| Session Summary | `session-summary` | Shows the signed-in account, server and DM counts when Discord connects, and notes reconnects. |  |

## What is not here

Plugins that rewrite Discord's own scripts, read its module graph, or change outgoing requests are not in this
list. The client has no JavaScript or CSS to rewrite, and the request hook is not wired up yet; when it is, the
outgoing half (silent typing, no track, no reply mention) can come back as real plugins.

## Tests

`crates/loader/tests/builtins.rs` loads and starts all 50 against `StandIn`, then runs a busy session — READY, guild,
channel, message, reaction, typing, presence, member, role, ban, invite, voice, relationship, call and delete events —
and fails if any plugin logs an error. The individual behaviour tests cover message logging, edits, keyword filtering,
URL cleaning, invisible characters, attachments and ghost pings.

