# Privacy

Endcord Phoenix runs on your computer inside Discord. It has no account system, no analytics and no telemetry of its
own.

Endcord itself contacts:

- GitHub releases, to check for and download updates. This can be turned off in the Updater settings, and offline mode
  stops it along with everything else below.
- #profiles on the Endcord server, as your signed-in account, to show other users' shared profiles. If that read
  fails, CustomProfile may read your profile mirror URL instead (the repository's `profiles-mirror` branch by default;
  it can be cleared in the plugin's settings).
- The Endcord server link only when you click it.

Plugins you turn on can contact the services they name:

- ClearURLs downloads its rule list from GitHub.
- Translate sends the selected text to Google Translate.
- AntiSnitch plays its alarm from a sound URL, and GlobalBadges asks `badges.equicord.org` for badges. Both addresses
  are in their settings.
- CustomProfile reads profile pictures and banners from the addresses in shared profiles.
- Any plugin using `net` can reach an HTTPS address it names. Those requests never carry Discord's cookies or token.
- Any plugin with the `requests` permission can send Discord API requests as your signed-in account through
  `ctx.discord.request`. The host adds Discord's session token outside the plugin; plugins cannot read your Discord
  token, email or phone number.

Everything Endcord stores stays in its data folder: `%APPDATA%\EndcordPhoenix` on Windows or
`~/.local/share/EndcordPhoenix` on Linux. Removing that folder removes all of it. Logs stay there too, and secrets
marked in plugin settings are redacted.
