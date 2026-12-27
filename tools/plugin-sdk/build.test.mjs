import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { access, mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { test } from "node:test";

const root = fileURLToPath(new URL(".", import.meta.url));
const build = (input, output) => execFileSync(process.execPath, ["build.mjs", input, output], { cwd: root });

test("a typed plugin bundles into a single working ES module", async () => {
    const folder = await mkdtemp(join(tmpdir(), "endcord-sdk-"));
    try {
        const output = join(folder, "plugin.mjs");
        build("examples/id-time.ts", output);
        globalThis.definePlugin = plugin => plugin;
        let command;
        let toast;
        const { default: plugin } = await import(pathToFileURL(output));
        plugin.start({ settings: { relative: false }, commands: { register: value => { command = value; } }, ui: { toast: value => { toast = value; } } });
        assert.equal(command.execute({ id: "175928847299117063" }), "<t:1462015105:F>");
        assert.equal(command.execute({ id: "no" }), "");
        assert.equal(toast, "Invalid Discord ID");
    } finally {
        delete globalThis.definePlugin;
        await rm(folder, { recursive: true, force: true });
    }
});

test("invalid API use fails before writing a bundle", async () => {
    const folder = await mkdtemp(join(tmpdir(), "endcord-sdk-"));
    try {
        const input = join(folder, "bad.ts");
        await writeFile(input, 'import { definePlugin } from "@endcord/api";\nexport default definePlugin({ name: "x", description: "x", authors: [], start(ctx) { ctx.ui.typo(); } });\n');
        const result = spawnSync(process.execPath, ["build.mjs", input, join(folder, "bad.js")], { cwd: root, encoding: "utf8" });
        assert.notEqual(result.status, 0);
        assert.match(result.stderr, /Property 'typo' does not exist/);
        await assert.rejects(access(join(folder, "bad.js")));
    } finally {
        await rm(folder, { recursive: true, force: true });
    }
});


test("plugins can also use the existing global API", async () => {
    const folder = await mkdtemp(join(tmpdir(), "endcord-sdk-"));
    try {
        const input = join(folder, "global.ts");
        const output = join(folder, "global.js");
        await writeFile(input, 'export default definePlugin({ name: "x", description: "x", authors: [], start(ctx) { ctx.ui.toast("hello"); } });\n');
        build(input, output);
        await access(output);
    } finally {
        await rm(folder, { recursive: true, force: true });
    }
});
