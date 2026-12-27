# Privacy audit follow-up

Rechecked the December 27 audit against the Phoenix 0.1.0 tree. The original report predates the permission,
storage and edit-hook changes. This is the remaining work, not a new security guarantee.

| Finding | Current status |
|---|---|
| P1.1 Linux window title and pets | Unavailable; no verified X11/Wayland ownership and restoration path. |
| P1.2 Message edits and history | Edit hooks and text-plugin settings exist. History responses still aren't hooked; only profile responses reach `http.onResponse`. |
| P1.3 Disabled plugins and permissions | Unapproved or disabled third-party sources aren't evaluated. Catalog evaluation of trusted modules has no live account/storage/log access; editing stopped settings only permits settings writes. Source and permissions are reviewed separately. API version 2 separates gateway observation, interception and interactive UI; version 1 retains its reviewed legacy capabilities. |
| P1.4 Platform validation | Six x64 compatibility targets and manual test checklist exist. Real Windows Stable/PTB sessions still need testing. |
| P1.5 Updates and docs | Signed release checks, explicit update opt-in and restricted downloads are in place. Custom repositories still require a matching trusted signature. |
| P1.6 Privacy and behavior | Sensitive fields filtered, overrides constrained, source shadowing rejected, session lookup bounded and cleared. Message Logger has expiry and clear; KeywordNotify has expiry and a no-log option. Badge refreshes coalesce and back off. Cached and fetched sounds and sprite sheets are structurally checked with size/type bounds; no unverified content hashes are pinned. |

| P2 | Current status |
|---|---|
| 1. Privacy dashboard | Session host/counter summary and cleared-on-restart storage controls. No persistent per-file activity history or separate Discord-only network profile. |
| 2. Permission review | Source hash, permissions and exact external hosts reviewed separately for third-party code. Built-ins show their permissions and warnings, not a universal per-capability approval dialog. |
| 3. Retention and deletion | Per-plugin sizes and last write, restart cleanup, Message Logger and KeywordNotify retention; restart-time, bounded session-only plugin storage that leaves disk files untouched. |
| 4. Network transport | HTTPS, destination checks, DNS pinning and redirect restrictions. Linux still uses a trusted curl binary; Windows uses WinHTTP. Cancellation is checked between blocking native calls. |
| 5. Encryption | Experimental feature-gated envelope, mock migration and native provider prototypes; not connected to the client or launcher. See [local storage design](LOCAL-STORAGE-DESIGN.md). |
| 6. Diagnostics | Preview before copying, no raw logs or plugin text, log size summary, bounded rotation and confirmed cleanup. Optional 1, 7 or 30 day line retention for both logs. |
| 7. Platform parity | Static compatibility and manual checklist; more native UI surfaces deliberately unavailable (see [hooking notes](HOOKING-NOTES.md)). |
| 8. Plugin integrity | Source SHA-256 review, no built-in shadowing or silent linked updates; signed offline index and exact source verification, confirmed disabled installation/update and previous signed source rollback. Network fetching, freshness and revocation services are not shipped. |
| 9. Granular permissions | Separate state, requests, profiles-only Discord API, scoped net hosts, users, clipboard and opening links; version 2 separates gateway observation, mutation and UI actions. Version 1 retains combined/implicit grants. |
| 10. Transparency | Privacy policy and in-client Privacy section. No dedicated first-run wizard. |

Windows data normally lives under the user's profile. Custom folders get a conservative [read-only DACL warning](WINDOWS-DATA-FOLDER.md) on normal launcher startup; no ACL is changed or guaranteed secure. Unix owner-only permissions and ordinary deletion do not replace encryption or secure erasure.
