# Signed plugin catalog

The launcher works with a signed local index and a local JavaScript source. It never contacts a server, starts Discord,
executes plugins or approves new capabilities during a catalog operation.

```sh
endcord-launch --list-plugin-catalog index.json index.sig
endcord-launch --preview-plugin-catalog index.json index.sig
endcord-launch --install-plugin-catalog index.json index.sig example-plugin example-plugin.js
endcord-launch --rollback-plugin-catalog example-plugin
```

All commands accept `--home PATH`. List verifies the index and prints its entries without reading the Endcord home.
Preview shows differences against recorded plugin approvals. Install also handles updates: it checks the actual file's
SHA-256, previews the signed capabilities and asks you to type `INSTALL`. Rollback asks for `ROLLBACK`. Close Discord
before either operation; the launcher checks the configured, last reported and default executable paths before writing.
These checks cannot prevent you from starting Discord concurrently.

The v1 index is UTF-8 JSON with exactly these fields:

```json
{
  "schema": 1,
  "plugins": [
    {
      "id": "example-plugin",
      "version": "1.0.0",
      "sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "permissions": ["net"],
      "networkHosts": ["api.example.com"]
    }
  ]
}
```

The detached signature is DER ECDSA P-256 over the bytes `EndcordPhoenix plugin catalog v1` followed by one NUL byte
and the exact index bytes, using SHA-256. The domain prefix keeps a catalog signature distinct from `SHA256SUMS.sig`.
Empty trust anchors, missing signatures, signatures for other bytes, unknown fields, duplicate IDs, reserved built-ins,
invalid versions or hashes and unsupported capabilities are refused. `discord-api` is reserved for the built-in profile
feature, not third-party catalog entries. Network declarations use the same exact host rules as the loader. Index size
is capped at 1 MiB and 512 entries; signatures at 72 bytes. Only the approval fields in the bounded local `config.json`
are read for preview.

A receipt under `catalog/` holds the signed index, detached signature and exact source of the current and previous
versions. Every operation rechecks both signatures and source hashes. Updates require a newer version and refuse an
existing manual or linked plugin, changed installed bytes or missing/invalid receipts. Rollback swaps the previous and
current source, so only one previous version is kept. Each install, update and rollback disables the plugin and removes
its source, permission and network approvals before writing new bytes. Other settings and plugin data are not changed.
A catalog signature is not user approval: review the actual plugin and its runtime-declared permissions in Endcord before
enabling it. The catalog does not execute code to compare runtime declarations to its signed metadata.

Cancellation does not write anything. Existing unreadable or linked destination files are refused. Catalog changes are
serialized with `catalog/change.lock`. If writing source fails and the old source is intact, Endcord restores its old
receipt, but leaves approvals revoked. If an interrupted write leaves a mismatch between the installed source and receipt,
the next operation refuses to overwrite either. Keep both files for local diagnosis; do not restore approvals by editing
config. If a stale lock remains after an interruption, only remove it when no catalog command is running.

No network catalog distribution or fetch is implemented. The existing updater's redirect behavior is unsuitable for an
arbitrary plugin source, and v1 intentionally contains no URL. There is no catalog freshness or revocation service; obtain
the signed index and source through a trusted channel. No production signature or release is created by these commands.
