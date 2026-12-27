# Privacy

Endcord Phoenix runs locally inside Discord. Endcord has no separate account system, analytics service or telemetry
endpoint of its own. Plugins can still process the events and message text that their declared capabilities expose;
only enable code you trust. Discord's own networking is not controlled by Endcord's offline mode.

## Network access

Endcord-managed destinations depend on features you enable:

- GitHub releases: manual update checks and optionally automatic checks. Automatic checks are off for new configurations.
- Custom Profile: if you opt in to its Discord API setting, the built-in plugin may read and post in the Endcord
  server's #profiles channel as your account. Showing other profiles is off by default. An optional mirror on
  raw.githubusercontent.com is blank by default; enabling it sends a request to that host. Shared profiles may cause
  picture loads from Discord's approved CDN hosts.
- ClearURLs downloads its rule list from raw.githubusercontent.com.
- Translate sends selected or automatically translated message text, and language settings, to translate.googleapis.com.
- GlobalBadges downloads its badge list from badges.equicord.org; it may load approved badge-service and Discord CDN images.
- Moyai and WebcamStartNotifier download their declared sound effects from raw.githubusercontent.com when first played;
  AntiSnitch downloads its declared alarm from www.myinstants.com. The oneko cat sprite on Windows is fetched from a
  pinned GitHub commit when not cached. Cached media stays on disk until cleared.
- Installing a linked third-party plugin downloads its source from the URL you choose. Updating it requires approving
  the replacement source; the saved link must not contain credentials or query tokens.
- A link is opened in your own browser or approved game launcher when a plugin explicitly requests it. That application
  has its own networking and privacy policy.

Built-in HTTPS calls use fixed approved destinations; third-party plugins can request exact external DNS hosts during
permission review, bound to their approved source. They don't carry Discord's session credentials. A plugin with access
to message content can still send that content to an approved host, so review code and destinations before enabling it. `discord.request` is distinct from HTTP interception: it is approved only for the built-in Custom Profile
and the specific profiles channel, with request limits. The host adds the account authorization privately. It does not
expose the authorization header to JavaScript. The optional state API keeps bounded observed metadata in memory,
not message bodies or credentials. Plugin-facing gateway objects and API responses are filtered for known
sensitive fields, and `discord.me()` exposes a limited set of public display fields. This is not a guarantee that message
text, free-form data or other user-supplied content contains no personal information.

Offline mode stops new Endcord-managed fetches and cancels in-flight network work where supported; synchronous native
network calls may only stop at a blocking-call boundary. Native Discord traffic, already-open external applications,
and already-cached local media are separate.

The Endcord Privacy section also shows a session-only list of plugin network destinations: plugin id, host, allowed and
blocked counts and byte total. This list lives only in memory and can be cleared from the page; it is never written to
disk and does not include URLs, query strings, headers or content.

## Local storage and diagnostics

Endcord keeps settings, plugin storage, snapshots, logs, caches, signed plugin catalog receipts and update data in `%APPDATA%\EndcordPhoenix` on Windows
or `~/.local/share/EndcordPhoenix` (or `$XDG_DATA_HOME/EndcordPhoenix`) on Linux. Plugin storage may include shared profiles
or logged messages. KeywordNotify keeps matched messages for seven days by default; setting its retention to zero disables the saved log without disabling notifications. Message Logger can optionally expire saved history after a chosen number of days. Catalog receipts retain the current and previous signed plugin source for rollback; full data purge removes them. Those files are not encrypted at rest; on Unix known data is restricted to the owning user. Windows custom data folders get a read-only ACL warning without changing permissions. New
snapshots preserve plugin switches rather than secret settings. Session-only plugin storage is optional and takes effect
after restart: plugins start with empty storage, writes stay in memory, and existing storage files and plugin settings
are untouched. Disabling it and restarting restores access to the saved storage. This is not a guarantee against OS
swap or dumps. Logs omit plugin-provided text and toast bodies;
Debug logging records event metadata and request outcomes without URLs or bodies. Preview diagnostics shows the exact report before you choose to copy it; it does not attach raw log lines or plugin error text. Older logs may contain private content. Optional log age limits remove older and undated lines from both Endcord logs on start, on change and periodically. On Linux, notification bodies are passed through
the session D-Bus service when the required system Python/Gio bindings are present; otherwise the notification is generic.
Your operating system's notification service can retain its own history.

The Privacy page lists saved plugin storage sizes and last write times without reading their contents. It can queue deletion
of individual or all plugin storage, current and rotated logs, old installer backup folders, or all known Endcord user
data on restart (with confirmation). Enabled plugins may create new storage after restart. Clearing legacy installer
backups leaves the current installation and update rollback intact. Deliberate deletion is irreversible; it is ordinary
filesystem deletion, not secure erasure. Discord's own data and unrelated files are not removed.
