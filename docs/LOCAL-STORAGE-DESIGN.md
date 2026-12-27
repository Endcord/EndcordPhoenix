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

## Experimental core

The off-by-default `endcord-common/protected-data-experiment` feature contains an isolated prototype. It uses
XChaCha20-Poly1305 with random per-file nonces, a random installation key, and authenticated installation/area/ID
binding. The key providers wrap a key with user-scope DPAPI on Windows or call the fixed system libsecret
`secret-tool` executable on Linux, passing the secret by stdin rather than arguments. A successful native key
lookup is cached in zeroizing process memory until replacement or exit; a failed lookup has a cooldown.
The executable is not called in tests.

Synthetic provider tests exercise authenticated envelopes, an interrupted mixed plaintext/ciphertext migration,
missing keys, lost markers, tampered files and exclusive locking. If both key metadata files are lost, a bounded
scan of known settings and storage entries rejects remaining ciphertext before any plaintext write. The prototype is not wired to existing
readers, writers, cleanup or any CLI command. Do not enable it against existing installations: native keyring
behavior, all concurrent access paths, backup transactions, migration interruption and locked purge semantics
must be tested together first. Old unknown backups are outside the prototype's known-file migration. No actual
user keyring or settings files have been inspected.
