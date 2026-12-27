# Privacy audit follow-up

Rechecked the December 27 audit against the Phoenix 0.1.0 tree. The original report predates the permission,
storage and edit-hook changes. This is the remaining work, not a new security guarantee.

| Finding | Current status |
|---|---|
| P1.1 Linux window title and pets | Unavailable; no verified X11/Wayland ownership and restoration path. |
| P1.2 Message edits and history | Edit hooks and text-plugin settings exist. History responses still aren't hooked; only profile responses reach `http.onResponse`. |
| P1.3 Disabled plugins and permissions | Unapproved or disabled third-party sources aren't evaluated. Catalog evaluation of trusted modules has no live account/storage/log access; editing stopped settings only permits settings writes. Source and permissions are reviewed separately. UI actions still aren't individually permissioned. |
| P1.4 Platform validation | Six x64 compatibility targets and manual test checklist exist. Real Windows Stable/PTB sessions still need testing. |
| P1.5 Updates and docs | Signed release checks, explicit update opt-in and restricted downloads are in place. Custom repositories still require a matching trusted signature. |
| P1.6 Privacy and behavior | Sensitive fields filtered, overrides constrained, source shadowing rejected, session lookup bounded and cleared. Message Logger has expiry and clear; KeywordNotify has expiry and a no-log option. Badge refreshes coalesce and back off. Cached sounds are size-limited and URL-restricted; not all assets are content-hash pinned. |

| P2 | Current status |
|---|---|
| 1. Privacy dashboard | Session host/counter summary and cleared-on-restart storage controls. No persistent per-file activity history or separate Discord-only network profile. |
| 2. Permission review | Source hash, permissions and exact external hosts reviewed separately for third-party code. Built-ins show their permissions and warnings, not a universal per-capability approval dialog. |
| 3. Retention and deletion | Per-plugin sizes and last write, restart cleanup, Message Logger and KeywordNotify retention. No session-only storage mode. |
| 4. Network transport | HTTPS, destination checks, DNS pinning and redirect restrictions. Linux still uses a trusted curl binary; Windows uses WinHTTP. Cancellation is checked between blocking native calls. |
| 5. Encryption | Not shipped; see [local storage design](LOCAL-STORAGE-DESIGN.md). |
| 6. Diagnostics | Preview before copying, no raw logs or plugin text, log size summary, bounded rotation and confirmed cleanup. No log age setting. |
| 7. Platform parity | Static compatibility and manual checklist; more native UI surfaces deliberately unavailable (see [hooking notes](HOOKING-NOTES.md)). |
| 8. Plugin integrity | Source SHA-256 review, no built-in shadowing or silent linked updates. No external package signature scheme. |
| 9. Granular permissions | Separate state, requests, profiles-only Discord API, scoped net hosts, users, clipboard and opening links; gateway observation and mutation still share a capability. |
| 10. Transparency | Privacy policy and in-client Privacy section. No dedicated first-run wizard. |

Windows data normally lives under the user's profile. Custom data folders do not get a verified new DACL;
Unix owner-only permissions and ordinary deletion do not replace encryption or secure erasure.
