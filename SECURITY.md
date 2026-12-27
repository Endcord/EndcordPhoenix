# Security

## Reporting a problem

Please use GitHub's private vulnerability reporting for this repository instead of opening a public issue. Include the
Endcord version, the Discord Phoenix build and platform, and enough steps to reproduce it. If the report is about a
downloaded update, keep the archive and `SHA256SUMS` around. Don't attach raw logs, messages, credentials or profile data.

## What matters here

Endcord runs inside Discord and can see what Discord sends and what you type before it is sent. Its protections include:

- The session authorization header stays in the native host; `ctx.net` calls do not carry Discord credentials. Direct
  `ctx.discord.request` requires the separate `discord-api` permission, explicit Custom Profile opt-in, a narrow endpoint
  allowlist and request limits. Session lookup is bounded to 512 MiB per region, 2 GiB of attempted reads and a
  three-second budget checked between reads. It stops at 256 matches, wipes its working buffer and candidates, and
  waits at least 30 seconds before another scan even after a failure. A safety limit or unavailable session is an
  error, not a reason to widen the search. Structured plugin-facing event and API data has a sensitive-field filter, and
  `ctx.discord.me()` returns public display fields only. Free-form message content may still contain private information.
- Plugins have separate QuickJS runtimes, declared permissions, time and memory limits and bounded storage. Third-party
  source is approved by exact SHA-256 before evaluation, and its declared permissions are approved separately before start.
  It cannot replace a built-in ID; changed bytes revoke prior approvals. Version 2 separates gateway observation,
  interception and interactive UI; version 1 retains its legacy capabilities.
- The offline catalog verifies a domain-separated signature and exact local source hash before confirmed install,
  update or rollback. Every change disables the plugin and revokes source, permission and network approvals.
  It does not fetch files, approve capabilities or execute plugin code; freshness and revocation services are absent.
- The network client restricts destinations, headers and redirects. Third-party exact host grants are tied to the source
  hash, reviewed permissions and the live activation; revoking a grant invalidates pending requests. On Linux the authorization secret does not go in
  a temporary curl configuration file or command-line argument. Offline mode prevents new Endcord requests.
- Data files use owner-only permissions on Unix; this is not encryption at rest. Windows custom folders get a
  conservative read-only ACL warning, not an ACL change or security guarantee. Native key-provider experiments are
  not wired into the production storage path. Logs and diagnostics omit plugin text.
- Media caches reject malformed, oversized or linked files. Sound and sprite bytes are structurally verified before use,
  not claimed to have a content-hash pin.
  The Privacy section's network activity list is memory-only and records hosts and counts, never URLs or content.
- Updates are checked against signed `SHA256SUMS` and binary headers. The release signing keys are not in the repository;
  see `docs/RELEASING.md`.
- Locators resolve to one function or fail. Discord builds Endcord does not recognise are left alone rather than
  patched at a guessed address.

No third-party plugin should be treated as trusted with confidential message content solely because it declares
permissions. Existing installed data and Windows live-hook behavior are separate from synthetic tests.

## Supported versions

Only the latest release and the current development branch get fixes. There is no older-version backport policy.
