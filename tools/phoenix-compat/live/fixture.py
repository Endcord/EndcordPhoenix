"""Build an isolated Linux test loader and seed one local-only Message Logger row."""
import argparse
from datetime import datetime, timezone
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parents[3]
OUTPUT = ROOT / "target/phoenix-compat/live-fixture"


def replace(path, old, new):
    text = path.read_text()
    if text.count(old) != 1:
        raise RuntimeError(f"Fixture insertion point changed in {path.name}")
    path.write_text(text.replace(old, new))


def build():
    OUTPUT.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory() as temporary:
        root = Path(temporary)
        for directory in ("crates", "plugins", "manifests"):
            shutil.copytree(ROOT / directory, root / directory)
        for filename in ("Cargo.toml", "Cargo.lock"):
            shutil.copy2(ROOT / filename, root)
        src = root / "crates/loader/src"
        menu = src / "message_history.rs"
        replace(menu, '    match &result {', '    if result.is_ok() { spawn_fixture(); }\n    match &result {')
        with menu.open("a") as out:
            out.write("\n" + Path(__file__).with_name("fixture.rs").read_text())
        receiver = src / "local_messages.rs"
        replace(receiver, 'pub(crate) fn queue(delete: bool, json: &str) -> Option<u64> {', '''pub(crate) fn queue(delete: bool, json: &str) -> Option<u64> {
    queue_event(if delete { "MESSAGE_DELETE" } else { "MESSAGE_UPDATE" }, json)
}

pub(crate) fn queue_event(kind: &str, json: &str) -> Option<u64> {''')
        replace(receiver, 'gateway::build(if delete { "MESSAGE_DELETE" } else { "MESSAGE_UPDATE" }, None, 0, json)',
                'gateway::build(kind, None, 0, json)')
        subprocess.run(["cargo", "build", "--locked", "--release", "-p", "endcord-loader", "--target-dir", str(OUTPUT)],
                       cwd=root, check=True)
    print(OUTPUT / "release/libendcord.so")


def seed(args):
    home = args.home.resolve()
    if not (home / "config.json").is_file() or not (home / "status.json").is_file():
        raise RuntimeError("Use the disposable Endcord test home after starting the fixture loader")
    if min(args.guild, args.channel) <= 0:
        raise ValueError("Guild and channel IDs must be positive")
    data = {
        "id": str((time.time_ns() // 1_000_000 - 1420070400000) << 22),
        "channel_id": str(args.channel), "guild_id": str(args.guild),
        "content": f"Endcord {args.flavor} local logger test",
        "timestamp": datetime.now(timezone.utc).isoformat(), "edited_timestamp": None,
        "type": 0, "flags": 0, "pinned": False, "mention_everyone": False, "tts": False,
        "attachments": [], "components": [], "embeds": [], "mentions": [], "mention_roles": [],
        "author": {"id": "0", "username": "Endcord Test", "global_name": "Endcord Test",
                   "discriminator": "0000", "avatar": None, "bot": True, "public_flags": 0},
    }
    destination = home / "message-menu-fixture.json"
    if destination.exists():
        raise FileExistsError("Move the previous test fixture aside first")
    with tempfile.NamedTemporaryFile(mode="w", dir=home, delete=False) as temp:
        json.dump(data, temp)
    Path(temp.name).replace(destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("build")
    add = commands.add_parser("seed")
    add.add_argument("--home", type=Path, required=True)
    add.add_argument("--guild", type=int, required=True)
    add.add_argument("--channel", type=int, required=True)
    add.add_argument("--flavor", choices=("stable", "ptb", "canary"), required=True)
    options = parser.parse_args()
    if options.command == "build":
        build()
    else:
        seed(options)
