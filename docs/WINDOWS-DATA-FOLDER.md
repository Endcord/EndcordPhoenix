# Windows custom data folders

On Windows Endcord does not set owner-only file permissions as it does on Unix. A custom `--home` or `ENDCORD_HOME`
may inherit access for other users. The launcher checks its existing root directory before normal startup and prints a
review message, without modifying an ACL or exposing paths, user names or SIDs.

The check opens a directory handle with `READ_CONTROL`, checks the owner against the current process account and
reads its self-relative DACL. It avoids UNC and mapped/removable drive paths, explicit parent traversal and reparse
points, and imposes size limits on the descriptor and token buffers. Missing, null, malformed or unfamiliar ACEs are
reported as unverified or unsafe; ordinary allow entries for another identity (including inherit-only grants) require
review. Ordinary allow entries naming only the current account, SYSTEM and the local Administrators group are a
limited root-directory observation, not an owner-only or effective-access guarantee.

The check does not inspect child ACLs, shares, privileges, group membership, inheritance races or other access paths.
It cannot establish encryption at rest. New folders, non-local paths and inaccessible descriptors get a warning rather
than an automatic permission change. Use Endcord's default data location or review the folder and its descendants in
Windows Properties > Security. No ACL is rewritten by Endcord.

Synthetic tests check the descriptor parser (including null and malformed DACLs, a different owner, inherit-only and
unknown ACEs). Windows x64 cross-compilation checks API use; a real Windows ACL behavior test is still required.
