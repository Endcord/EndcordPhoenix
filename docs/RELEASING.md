# Releasing

1. Run **Release** manually on the candidate commit. The workflow builds the Windows and Linux x64 archives, tests an extracted archive with a signed test update and rollback, and runs its checker against official Stable and PTB Phoenix packages. Review all four compatibility reports.
2. On each release platform, install the candidate archive into a clean test directory. Follow the live checklist in
   [TESTING.md](TESTING.md), covering Stable and PTB with separate Endcord homes, settings pages, edits, privacy
   activity, observed state, Message Logger and a locally customized profile. On Linux, test both Message Logger actions
   with disposable data and verify the deleted-text color changes and the row disappears after removal. Keep another
   channel running while testing restart. Record the OS, Phoenix channel and version, Endcord commit, and outcomes in the
   draft notes.
3. Set the workspace version, commit, and push a matching `vX.Y.Z` tag. The workflow repeats the automated checks and creates a draft release.
4. Sign and upload the draft's `SHA256SUMS` from the offline signing machine. Verify the signed package and exercise an update from the last published release and rollback on each platform before publishing the draft.

   ```sh
   gh release download vX.Y.Z --pattern SHA256SUMS
   openssl dgst -sha256 -sign endcord-release.pem -out SHA256SUMS.sig SHA256SUMS
   gh release upload vX.Y.Z SHA256SUMS.sig
   gh release edit vX.Y.Z --draft=false
   ```

To rehearse with the actual prior binaries, verify and unpack the previous published archive and the candidate archive.
Run this from the source checkout with OpenSSL available:

```sh
ENDCORD_PREVIOUS_PACKAGE_DIR=/path/to/unpacked-previous \
ENDCORD_PACKAGE_DIR=/path/to/unpacked-candidate \
cargo test --locked --release -p endcord-common --test packaged_update -- --ignored
```

This runs against a temporary install and a disposable signing key. The rollback comparison checks the prior files byte for byte.

## Standalone setup

The release workflow also builds `endcord-phoenix-setup-windows-x64.exe` and
`endcord-phoenix-setup-linux-x64.run`. Setup downloads the latest stable release from
the official repository, verifies its signed version, checksums and executable formats,
then runs the verified launcher with `--install` in a temporary folder. It can also
update or repair an existing per-user install and rewrites its menu shortcut. No elevation
is needed.

On Linux, setup needs curl and the same system libraries as the release. Run
`chmod +x endcord-phoenix-setup-linux-x64.run` before opening it. When started outside a
terminal it asks with kdialog or zenity. `endcord-setup --verify` downloads and verifies
the published files without installing anything. Test Windows setup in a clean user
session before publishing it.

## Signed updates

`SHA256SUMS` comes through the same channel as the files it lists, so on its own it only catches a broken download.
Anyone who could publish a release (a stolen GitHub token, a compromised workflow) could publish matching sums too. A
signature made with a key that never touches GitHub closes that: the updater installs nothing unless `SHA256SUMS.sig`
verifies under a key built into Endcord (`SIGNING_KEYS` in `crates/common/src/update.rs`). The idea is Electron
Endcord's (its `docs/adr/0001-signed-updates.md`).

Signing happens on your own machine, never in the workflow, since a workflow can be changed to send its secrets
anywhere.

The current primary and backup public keys are already embedded in `SIGNING_KEYS`. Before the first release, confirm the
offline private key matches the first entry with the command below. Keep both private keys offline (a USB stick, a
password manager). For a future rotation make two new keys the same way; losing both ends updates, and a new key then
needs a release people install by hand.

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
