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

## Live release checklist

Use a clean unpacked candidate archive and a separate `ENDCORD_HOME` for each Phoenix channel. Start with Stable and PTB
on each release platform; test Canary where available. Record the operating system, Phoenix channel and version, build
fingerprint, Endcord commit, and outcome for every item in the release notes.

### Start and hooks

- [ ] `endcord-launch` starts the candidate and Discord reaches its normal main window.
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
