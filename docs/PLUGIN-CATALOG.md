# Signed plugin catalog preview

`endcord-launch --preview-plugin-catalog index.json index.sig [--home PATH]` checks a local catalog without starting
Discord or contacting a server. It verifies the signature against the public release keys already in Endcord. It shows
source-hash changes and permission/host differences against recorded plugin approvals; it never grants permissions.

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
are read for comparison. No source, settings, plugin storage or Discord session is read.

This is a preview format, not a package installer or registry service. It does not check downloaded source bytes, verify
plugin runtime declarations, install or enable a plugin, track an installed version, enforce catalog freshness, or update
or roll back code. Even an index signed by the release key is not approval of any plugin. Every changed source must be
reviewed and approved with its exact permissions and hosts through Endcord's existing controls.
