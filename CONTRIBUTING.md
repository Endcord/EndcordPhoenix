# Contributing

Thanks for wanting to help. Endcord Phoenix runs inside Discord's process, so a bad change can crash someone's client
or break their messages. Keep changes small, tested, and easy to undo.

## Getting set up

You need Rust 1.88 or newer, a C compiler for QuickJS, and Node.js 22 for the profiles mirror test.

```
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
```

`endcord-check` reads a Phoenix executable from disk without starting it:

```
cargo run --release -p endcord-loader --bin endcord-check -- --full <path to discord-phoenix>
```

On Windows, the locator tests also accept `ENDCORD_PHOENIX_EXE`:

```
ENDCORD_PHOENIX_EXE=<path> cargo test -p endcord-loader --test settings_map -- --ignored
```

The Linux Message Logger locators have real-build tests too:

```
ENDCORD_PHOENIX_EXE=<path> cargo test --release -p endcord-loader --lib relocate_menu_and_color_without_recorded_addresses -- --ignored
```

## What a change should look like

- One concern per commit. Lowercase, imperative subject, no scope prefix unless it helps: `loader: stop hooking a
  moved serializer`.
- No fixed offsets in the loader. Locate functions by their shape or strings, and make a miss disable that feature
  instead of guessing. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/HOOKING-NOTES.md](docs/HOOKING-NOTES.md).
- A new or changed hook needs a check in `endcord-check` when it can be verified from a file, and a test for the pure
  part. A locator that has only been tried against one build is still a guess.
- Clean-room: do not copy code from Sunbird, Equicord, or any other Phoenix mod. Reading docs and behavior is fine.
- Plugins stay in `plugins/`, declare what they use in `permissions`, never ask for the token, and get a test in
  `crates/loader/tests/`. No plugin should need a patched Discord.
- Keep secrets out of logs, errors and test data. Use fake ids and fake tokens.
- Write comments only where the reason is not obvious from the code. Short plain sentences, no essays.
- Prose, comments and commit messages: no em dashes and no semicolons in prose. Keep it plain.

## Adding a plugin

1. Copy a small existing plugin that is close to what you need.
2. Add it to the list in `crates/common/src/lib.rs`.
3. Add tests under `crates/loader/tests/builtins.rs` or one of the plugin test files.
4. Add a row to `docs/PLUGINS.md`. If Phoenix cannot do part of Endcord's version, say what differs instead of hiding
   it.

## Updating for a new Phoenix build

1. Build `endcord-check` in release mode and run `--full` against the new executable.
2. Fix what fails. For page builders and serde hooks, measure the new build and add it to the tables rather than
   loosening the checks.
3. Run `ENDCORD_PHOENIX_EXE=<exe> cargo test --release -p endcord-loader --test settings_map -- --ignored` on Linux
   or Windows to exercise the real-build tests.
4. Put the build fingerprint and what you ran in the commit message.

## AI help

Using an AI assistant is fine if you understand the change and have run the checks. Do not paste unreviewed generated
text into issues or pull requests, and say in the commit footer when a tool wrote a substantial part of the change
(`Assisted-by: <tool>`).
