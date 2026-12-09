# The profiles mirror

CustomProfile shares profiles through **#profiles** on the Endcord server: each Endcord user's profile is one message
there. Endcord's Electron version reads that channel's whole history with the signed-in account. Phoenix gives plugins
no way to read a channel's history, so on Phoenix a profile only showed once Discord happened to send its message live.
That's why other people's profiles sometimes showed and sometimes didn't.

The mirror fixes that. A GitHub Action reads #profiles with a bot every ten minutes and publishes what it found as
`profiles.json` on this repository's `profiles-mirror` branch. CustomProfile reads that file (its **Shared profiles
copy** setting), every ten minutes and when Discord connects. It checks each profile with Endcord's own rules, exactly
as it checks a message Discord sends it.

## What the file holds

Only profile messages: ones that start with `ecp1 `, or end with Endcord's `ecp2` spoiler line. It keeps the newest
message of each author: the author's id, the message's id, its text, and its files' names and addresses (a profile
picture uploaded with the message). It also holds the channel's newest message id, so the plugin knows a profile that
is missing from the file was deleted. Nothing else from the server goes in.

The file is public. The messages in it are already visible to everyone in the Endcord server, but the mirror puts them
on GitHub too. Say so in #profiles, so people sharing a profile know.

## Setting it up (once)

1. **A bot.** At <https://discord.com/developers/applications>, create an application and open its **Bot** page.
   - Turn on **Message Content Intent**. Without it, Discord sends the bot messages without their text.
   - Under **Token**, press **Reset Token** and copy the token. It's a password: keep it out of chats and files.
2. **Into the server.** On the **OAuth2** page, under **URL Generator**:
   - choose the `bot` scope;
   - choose the **View Channels** and **Read Message History** permissions (permissions number `66560`);
   - open the link and add the bot to the Endcord server.

   If #profiles is private, give the bot's role access to it.
3. **The secret.** In this repository on GitHub, open **Settings → Secrets and variables → Actions**. Add a secret named
   `PROFILES_BOT_TOKEN`, with the bot's token as its value.
4. **The first run.** Open **Actions → Profiles mirror → Run workflow**. After it finishes, the `profiles-mirror` branch
   has `profiles.json`, and the schedule takes over from there.

The plugin's default address is
`https://raw.githubusercontent.com/Endcord/EndcordPhoenix/profiles-mirror/profiles.json`. If the repository is
somewhere else, or private (raw.githubusercontent.com can't serve a private file to the plugin), put the right address
in CustomProfile's **Shared profiles copy** setting. Leave the setting empty to turn the mirror off.

## Running it by hand

```sh
PROFILES_BOT_TOKEN=… node tools/profiles-mirror/mirror.mjs profiles.json
node --test tools/profiles-mirror/
```

`PROFILES_CHANNEL_ID` points it at another channel, for trying it on a server of your own.

## Limits

- GitHub may start a scheduled run some minutes late, and raw.githubusercontent.com caches the file for a few minutes.
  So a new profile can take up to about 20 minutes to reach Phoenix users. A message Discord sends live shows at once,
  as before.
- A profile picture uploaded with a message has a Discord address that expires after about a day. Every run writes the
  current address, so a picture only goes missing while the mirror isn't running.
- If the bot can't read the channel (a missing permission), reads it without the messages' text (the Message Content
  intent is off), or finds no profile at all, the run fails, and the last published copy stays as it is.
