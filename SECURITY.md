# Security

## Reporting a problem

Please use GitHub's private vulnerability reporting for this repository instead of opening a public issue. Include the
Endcord version, the Discord Phoenix build and platform, and enough steps to reproduce it. If the report is about a
downloaded update, keep the archive and `SHA256SUMS` around.

## What matters here

Endcord runs inside Discord and can see what Discord sends and what you type before it is sent. The parts that keep
that safe are:

- Plugins never receive your Discord token or cookies. `ctx.net` requests carry neither, and `ctx.discord.me()` leaves
  out your email and phone.
- Each plugin has its own QuickJS runtime, declared permissions, time and memory limits, and capped storage.
- Endcord's own downloads are checked against the release's `SHA256SUMS`, the signature once release keys are set up,
  and the binary headers. Nothing downloaded is run as a program.
- Locators resolve to one function or fail. Discord builds Endcord does not recognise are left alone rather than
  patched at a guessed address.
- The release signing keys are not in the repository. See `docs/RELEASING.md`.

Out of scope: crashes or data loss inside Discord Phoenix itself, and plugins contacting services you turned on.

## Supported versions

Only the latest release and the current `architecture` branch get fixes. There is no older-version backport policy.
