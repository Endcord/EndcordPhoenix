# Releasing

1. Set the workspace version in `Cargo.toml`, commit, and push a tag `vX.Y.Z` that matches it. The Release workflow
   tests, builds and publishes the files, the zip and `SHA256SUMS`.
2. Sign `SHA256SUMS` and upload the signature, once the signing keys below exist:

   ```
   gh release download vX.Y.Z --pattern SHA256SUMS
   openssl dgst -sha256 -sign endcord-release.pem -out SHA256SUMS.sig SHA256SUMS
   gh release upload vX.Y.Z SHA256SUMS.sig
   ```

   Until the signature is up, the Updater page says the release "isn't signed yet" and installs nothing. The next check,
   ten minutes later or from the button, picks it up.

## Signed updates

`SHA256SUMS` comes through the same channel as the files it lists, so on its own it only catches a broken download.
Anyone who could publish a release (a stolen GitHub token, a compromised workflow) could publish matching sums too. A
signature made with a key that never touches GitHub closes that: the updater installs nothing unless `SHA256SUMS.sig`
verifies under a key built into Endcord (`SIGNING_KEYS` in `crates/common/src/update.rs`). The idea is Electron
Endcord's (its `docs/adr/0001-signed-updates.md`).

Signing happens on your own machine, never in the workflow, since a workflow can be changed to send its secrets
anywhere.

Make two keys, the one every release uses and a backup, and keep both offline (a USB stick, a password manager). Losing
both ends updates: a new key then needs a release people install by hand.

```
openssl ecparam -name prime256v1 -genkey -noout -out endcord-release.pem
openssl ecparam -name prime256v1 -genkey -noout -out endcord-release-backup.pem
openssl ec -in endcord-release.pem -pubout -outform DER | tail -c 65 | xxd -p -c 65
openssl ec -in endcord-release-backup.pem -pubout -outform DER | tail -c 65 | xxd -p -c 65
```

`SHA256SUMS` ends with a `version vX.Y.Z` line, signed along with the hashes, and the updater refuses sums that name
another release, so an old signed release can't come back under a newer tag.

Put the two hex lines in `SIGNING_KEYS`. From the release that ships them, every later release has to be signed. The
check is `endcord_common::p256`, an ECDSA P-256 verifier with no dependencies, tested against signatures OpenSSL made.
