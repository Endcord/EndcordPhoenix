# Encrypted local storage (proposal)

Settings and plugin storage are currently JSON on disk. File permissions are useful but do not protect copied
files, old backups, or data read by another process running as the same user. Encryption at rest is not shipped.

Use a random per-installation data key and authenticated encryption for storage and settings. On Windows, wrap the
key with user-scoped DPAPI (not machine-scoped DPAPI). On Linux, save the key through a Secret Service collection
with libsecret; no plaintext key-file fallback. Keep a versioned envelope with a fresh nonce and authenticated
associated data binding it to the plugin ID and storage area. Do not expose keys through the plugin API.

Before changing the shared launcher/runtime file access path, decide how a locked or absent keyring is handled.
Do not start a secret-dependent plugin or write new plaintext on decryption failure; instead report a generic
locked-storage state. Deletion should work while locked. A headless Linux install without a Secret Service
provider needs an explicit supported mode, not a silently weaker default.

Migration should be opt-in initially. Authenticate and durably write the replacement before replacing the
existing JSON; never put the originals in a new plaintext snapshot or diagnostic. An interrupted migration
must be recoverable. Explain that ordinary deletion does not erase filesystem history, external backups
or copies other processes already made. Preference backups remain allowlisted and contain no secrets.

Tests before enabling this mode: locked/missing keyrings; ciphertext tampering and wrong area/ID; interruption
at each migration step, concurrent launcher/runtime access, unavailable keys after reinstall, explicit purge
while locked, and native Windows/Linux keyring tests. This is separate from the current cleanup controls.

## Integration blockers

A single encrypted file API must replace all settings and storage readers and writers, not just the plugin host:

- The loader host reads and writes both areas. The plugin reload watcher also reads settings directly.
- The settings page reads, edits and preserves unreadable settings files. It must distinguish a locked keyring
  from corrupt JSON so it never rewrites an encrypted file as defaults or creates a plaintext recovery file.
- Preference backup preview and import read and write settings independently; the legacy profile scrub still
  reads settings directly. These must use the same locked-state and migration rules.

The OS providers and migration still need native Windows and Linux integration tests before this can be enabled.
No encrypted file format or plaintext key fallback is shipped. Session-only plugin storage is a separate option
for limiting new disk writes; saved settings and existing storage files remain unencrypted.
