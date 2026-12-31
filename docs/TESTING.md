# Testing

Automated checks cover the code and the measured Phoenix builds. The live checks below are still required before
publishing a release, especially on Windows where this repository's maintainers cannot launch Discord in CI.

## Automated

Run from the repository root:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
cargo clippy --locked --target x86_64-pc-windows-gnu --workspace --all-targets -- -D warnings
python3 -B tools/phoenix-compat/test_pins.py
node --test tools/profiles-mirror/mirror.test.mjs
```

Plugin SDK checks:

```sh
cd tools/plugin-sdk
npm ci --ignore-scripts --no-audit --no-fund
npm run check
npm test
npm run build
cd ../..
ENDCORD_SDK_PLUGIN="$PWD/tools/plugin-sdk/dist/id-time.js" cargo test --locked -p endcord-runtime --test sdk_bundle -- --ignored
```

Compatibility checks for every available Phoenix target (Linux and Windows x86-64, Stable, PTB and Canary):

```sh
cargo build --locked --release -p endcord-loader --bin endcord-check
target/release/endcord-check <Discord executable> --full
```

A full report should pass all 17 checks on every supported x64 build. `client.edit_message` is one of them; if it is
missing or off, check `status.json` and the Endcord log before publishing.

## Local performance measurements (2026-12-27)

Fedora x64, optimized builds, no Discord process launched. Three runs of
`every_builtin_loads_with_a_name_and_settings` construct, load, start and drop one StandIn VM per catalog entry.
This is a repeatable synthetic load test, not the time Discord spends starting or the memory of all plugins running together.

| Catalog | Median wall time | Median peak RSS |
|---|---:|---:|
| 76 built-ins (before API v2) | 0.50 s | 12,208 KiB |
| 93 built-ins (API v2) | 0.60 s | 13,084 KiB |

Time per plugin was about 6.6 ms and 6.5 ms respectively. The Stable Linux full static checker took 11.41 s
before the changes and 11.30 s on the API v2 candidate; these are single runs, not a statistically significant
speedup. The six candidate full scans took 10.87 to 14.67 s each (about 653 to 874 MiB peak RSS).
A synthetic 512×512 GIF encode/decode took 2.18/1.31 ms in release mode. Full client startup and actual
Discord memory/render latency still need isolated live measurements.

The release workspace suite passed 437 tests with no failures (11 ignored by default). Both SDK bundle tests
were then run explicitly, and the five Node SDK, six pin and four mirror tests passed. Linux and Windows x64
Clippy passed with warnings denied. The unknown ELF test returned exit 1 with all 17 native checks refused.

## Isolated Linux startup smoke (0.1.0, 49d2d07)

Fedora 45 x64, Canary 2.0.102221, private mount/PID/network namespaces and virtual KWin Wayland.
A new HOME, XDG profile and ENDCORD_HOME were used with offline mode and updates disabled.
The launcher exited successfully, status reached running after 12.46 s (locator scan 1.91 s),
19/19 reported hooks were active and the five enabled plugin VMs started. Process RSS was about
390 MiB shortly after startup. No gateway events were received or messages sent. The process and
its temporary profile were removed after the test.

The disposable profile has no authenticated account and virtual screen capture was unavailable.
This verifies startup and hook activation, not visual settings navigation, commands, Message Logger
activity or a signed-in session. The page, built-in, plugin-wave, host and log synthetic tests passed;
the remaining interaction items below still require a test account.

## Candidate verification (0.1.0, ff2f218)

The release workspace passed 484 tests, with 11 ignored by default and no failures. Both SDK bundle
tests were run explicitly. SDK type checking, five Node SDK tests, the SDK build, six pin tests and
four mirror tests passed. Release Clippy passed on Linux and Windows x64 with warnings denied.
The optional protected-data experiment passed five synthetic tests; the default runtime does not
use it. No OS keyring or real user data was used.

All six pinned executables passed the full static checker (17/17). An unrelated ELF was rejected
with exit 1 and all 17 checks refused. Times include concurrent test workload:

| Target | Full check | Wall time | Peak RSS (KiB) |
|---|---:|---:|---:|
| Linux Stable | 17/17 | 15.72 s | 667836 |
| Linux PTB | 17/17 | 15.79 s | 668116 |
| Linux Canary | 17/17 | 13.14 s | 695096 |
| Windows Stable | 17/17 | 13.75 s | 851728 |
| Windows PTB | 17/17 | 10.98 s | 852200 |
| Windows Canary | 17/17 | 11.93 s | 895708 |

The 123-entry synthetic catalog load test took 0.74, 0.72 and 0.73 s (median 0.73 s,
13248 KiB median peak RSS). This is about 5.9 ms per plugin, not a live client benchmark.

A second isolated Linux Canary 2.0.102221 startup reached running in 13.26 s, with a 1.93 s
locator scan, 19/19 active hooks, five enabled VMs and 396176 KiB process RSS. The launcher
exited successfully, the client terminated cleanly and the temporary profile was removed.
There were no crash/fault markers or gateway events. Virtual display capture was unavailable.
Signed-in interactions, visual settings and live Windows runs remain unverified.

## Windows live report (0.1.0, 2027-01-01)

A live Windows check was reported on Discord Development Phoenix 2.0.102043 with commit `ae7b267` and package
SHA-256 `c7cd9f149f8b762728d45c14d6fcf7f5c41a5b4809ec5da051f0ad968ffb13c6`. It used a separate `dev-home` and left
the real `%APPDATA%\EndcordPhoenix` settings untouched.

- Stable 2.0.102170 `endcord-check --full` passed 17/17.
- Development 2.0.102043 `endcord-check --full` passed 15/17. `client.edit_message` and
  `message_logger.menu` are unavailable there and the Endcord page showed them as warnings.
- Endcord, Plugins and Updater pages opened and stayed open. Plugins showed 123 total, search, tags and cards.
- The Silent Typing settings panel opened. Hide typing was toggled on and off, and
  `dev-home\settings\silent-typing.json` updated each time.
- Start minimized was toggled on the Endcord page. The page redrew at once and `config.json` recorded
  `start_minimized: true`.
- After restart with the same `dev-home`, all three pages opened and both settings were preserved.
- No crash, blank page, hang, silent exit or lost setting was observed.

Stable and PTB live UI checks remain open because the test account had no access on Stable and PTB was
blocked by the account gate.

## Live release checklist

Use a clean unpacked candidate archive and a separate `ENDCORD_HOME` for each Phoenix channel. Start with Stable and PTB
on each release platform; test Canary where available. Record the operating system, Phoenix channel and version, build
fingerprint, Endcord commit, and outcome for every item in the release notes.

### Start and hooks

- [ ] `endcord-launch` starts the candidate and Discord reaches its normal main window; without `--exe` on Windows it
      picks a current versioned Phoenix install rather than the old standalone `DiscordPhoenix` app.
- [ ] `status.json` reaches `"state": "running"` and lists `client.send_message`, `client.edit_message` and the expected
      platform hooks as active.
- [ ] The log has no crash-guard entry, no repeated feature failures, and no private message text or toast body.
- [ ] `endcord-launch --plain` and safe mode start Discord without Endcord.

### Settings pages

- [ ] Endcord shows its header and the sections General, Privacy, Files and plugins, Developer, Troubleshooting and
      About, with readable cards and no clipped controls.
- [ ] Plugins shows counts, search, tags, cards and a two-column layout on wide windows.
- [ ] Open and close the sidebar position, Show and Filter by tags drop-downs. Search narrows cards and Backspace,
      Escape and clicking away behave normally.
- [ ] Open a plugin settings panel, toggle a setting, change a choice, type a number/text value and verify
      `settings/<id>.json`, then close it with the cross and the gear.
- [ ] A multiline setting accepts lines and a password field stays masked, including in error messages and logs.
- [ ] With ColorContrast enabled, open its declarative checker page, change the colors, and use Check contrast.
      Verify the saved draft is used, then open a regular plugin's settings to check the original layout.
- [ ] Version 2 plugin permission cards list gateway-read, gateway-write and ui-actions only where declared.
      Installing a legacy plugin still uses its reviewed version 1 permissions.
- [ ] Custom Profile opens, Save writes a local profile, and a saved name, colour or picture appears after the next
      profile open or restart. The old email/phone fields are absent.
- [ ] Reload plugins, Clear cache, Preview diagnostics and Copy reviewed report, Restart and Safe mode work from their
      buttons.
- [ ] Preview diagnostics shows the exact report before copying. Copy reviewed report copies that preview, Close preview
      hides it, and no raw log lines or plugin text appear.

### Edits, state and privacy

- [ ] Enable ZeroWidthSanitizer and PolishWording. Send a test message, edit it to add a zero-width character and
      `dont`, and verify the edit reaches Discord cleaned as `don't`. Disable Sanitize edits and verify an edit with an
      invisible character is left alone.
- [ ] New messages still go through the same text plugins and sticker/attachment hooks; text commands still work.
- [ ] Right-click a message and open Copy ID items and Channel Details. Channel Details shows the observed channel,
      type, server and slowmode/voice limits when present.
- [ ] Trigger an allowed plugin request and a blocked one (for example ClearURLs rules or an unapproved request).
      Privacy shows the plugin, host and counts, never a URL or message text. Clear network activity removes the rows.
- [ ] Offline mode stops new Endcord requests and cancels in-flight ones at the next check boundary.
- [ ] In plugin settings, Message Logger's Clear saved history removes its saved file entries without removing visible
      messages.
- [ ] On Privacy, each saved plugin storage file lists its size and last write time without showing its contents.
      Clearing one plugin's storage removes only that file after restart; Clear plugin storage removes all plugin
      storage; Clear logs removes current and previous log files after restart; Remove legacy installer backups removes
      only old backup-bin and backup-gui folders. Each asks for confirmation and Cancel keeps the data.
- [ ] Developer Log shows current and previous log sizes when present, and opens the log only if it exists.
- [ ] Set log retention to seven days in a separate test home and verify old log lines expire. Reset it to Size limit only.
- [ ] Enable session-only plugin storage, restart and verify a storage-using plugin writes no new storage file.
      Stop/start the plugin in the same session, then restart Discord and confirm its in-memory data is cleared.
      Disable the option and restart; the previous disk data and settings are still available.

### Built-in plugins

- [ ] With UnitConverter and DecodeBase64 on, `/convert 10 km to mi` shows the conversion and `/decodebase64 aGk` copies
      `hi`; neither posts a message.
- [ ] Right-click an observed message and run Word Count and Server Info. Word Count counts words and code points for
      recent messages and forgets them after READY or restart; Server Info shows only observed server metadata.
- [ ] Enable KeywordNotify, set retention to 0 and send a matching message: the notification still appears and
      `storage/keyword-notify.json` stays empty. With retention above 0, entries expire after the chosen days and Copy
      log drops expired entries.
- [ ] With GlobalBadges on, Refetch shows a toast, overlapping requests are not duplicated, and a failed or invalid
      reply keeps the previous badge list.

- [ ] Try the new text and state tools with disposable inputs. Check that results stay local and state tools
      show only observed data.
- [ ] Open Palette Library, save a palette, export and import it, then preview and delete it. No native theme
      change should occur. Try an image command with a small synthetic PNG and reject oversized input.
- [ ] In a separate test home, exercise the signed local catalog with a test fixture: preview, install, approve,
      update and rollback. Changed sources must stay disabled until reviewed again. Reject a tampered index or
      source; do not use a production signing key for the fixture.

### Message Logger and context menu

- [ ] Right-click a disposable test message and run the Message Logger history actions. Deleted-message colour changes
      and the row disappears only after Discord confirms the frame.
- [ ] Delete a disposable message; it stays visible with the chosen deleted style. Edit another message and check its
      earlier version appears.
- [ ] Remove history and confirm the saved `storage/message-logger.json` entry is removed.

### Launcher and updates

- [ ] `endcord-launch --install` creates the platform install entry and `--uninstall` removes it; on Windows check the
      Start menu shortcut and Apps & Features entry and that user data stays unless explicitly purged.
- [ ] `endcord-launch --restart` restarts only the matching channel and keeps Endcord running while another channel is
      open.
- [ ] `--check-update` respects offline mode. On a prior release, update to the candidate and roll back, verifying files
      return byte for byte.
- [ ] After three early closes, the next start holds plugins back and names them on the Endcord page.
