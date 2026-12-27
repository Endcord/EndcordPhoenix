# The profiles mirror

CustomProfile shares profiles through #profiles on the Endcord server, one message per Endcord user. On Windows and
Linux, CustomProfile may read that channel's history with your signed-in account through `ctx.discord.request` only
when both "Show other Endcord users' custom profiles" and "Allow Discord API for profiles" are enabled. Both are off by default.

The mirror is the fallback for when that channel read fails (for example, when you aren't in the Endcord server, or a
build has no request support). A GitHub Action reads #profiles with a bot every ten minutes and publishes what it found
as `profiles.json` on this repository's `profiles-mirror` branch. CustomProfile reads that file only after a failed
channel read or a mirror setting change. It checks each profile with Endcord's own rules, exactly as it checks a
message Discord sends it.

## What the file holds

Only profile messages: ones that start with `ecp1 ` or end with Endcord's `ecp2` spoiler line. For each author it keeps
the newest one: the author's id, the message's id, its text, and its files' names and addresses (a profile picture
uploaded with the message). It also holds the channel's newest message id, so the plugin knows that a profile missing
from the file was deleted. Nothing else from the server goes in.

The file is public. The messages in it are already visible to everyone in the Endcord server, but the mirror puts them
on GitHub too. Say so in #profiles, so people sharing a profile know.

## Setting it up

1. Create a bot. At <https://discord.com/developers/applications>, create an application and open its Bot page.
   - Turn on Message Content Intent. Without it, Discord sends the bot messages without their text.
   - Under Token, press Reset Token and copy the token. It's a password, so keep it out of chats and files.
2. Add it to the server. On the OAuth2 page, under URL Generator:
   - choose the `bot` scope
   - choose the View Channels and Read Message History permissions (permissions number `66560`)
   - open the link and add the bot to the Endcord server

   If #profiles is private, give the bot's role access to it.
3. Add the secret. In this repository on GitHub, open Settings, Secrets and variables, Actions. Add a secret named
   `PROFILES_BOT_TOKEN` with the bot's token as its value.
4. Run it once. Open Actions, Profiles mirror, Run workflow. After it finishes, the `profiles-mirror` branch has
   `profiles.json`, and the schedule takes over from there.

The plugin's mirror setting is empty by default. To explicitly use the public Endcord mirror, enter
`https://raw.githubusercontent.com/Endcord/Endcord/profiles-mirror/profiles.json` in CustomProfile's "Profiles mirror"
setting. Only the approved raw.githubusercontent.com host is accepted. Leave the setting empty to keep it off.

## Running it by hand

```sh
PROFILES_BOT_TOKEN=… node tools/profiles-mirror/mirror.mjs profiles.json
node --test tools/profiles-mirror/mirror.test.mjs
```

`PROFILES_CHANNEL_ID` points it at another channel, for trying it on a server of your own.

## Limits

- The direct channel read is used first; the mirror only matters while it fails. GitHub may start a scheduled run some
  minutes late, and raw.githubusercontent.com caches the file for a few minutes, so a new profile can take up to about
  20 minutes to reach users relying on the mirror. A message Discord sends live still shows at once.
- A profile picture uploaded with a message has a Discord address that expires after about a day. Every run writes the
  current address, so a picture only goes missing while the mirror isn't running.
- If the bot can't read the channel (a missing permission), reads it without the messages' text (the Message Content
  intent is off), or finds no profile at all, the run fails and the last published copy stays as it is.
