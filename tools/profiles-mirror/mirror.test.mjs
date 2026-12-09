import assert from "node:assert/strict";
import { test } from "node:test";

import { collect, isProfile } from "./mirror.mjs";

const message = (id, author, content, attachments) => ({ id, author: { id: author }, content, attachments });

test("the newest profile of each author is kept, other messages are left out", async () => {
    const pages = [
        Array.from({ length: 100 }, (_, index) => message(String(1000 - index), "9", index === 0 ? 'ecp1 {"username":"newest"}' : "hello")),
        [
            message("800", "9", 'ecp1 {"username":"older"}'),
            message("700", "7", 'Panda\n-# ||ecp2 {"username":"panda"}||', [{ filename: "a.png", url: "https://cdn.discordapp.com/a.png", size: 3 }]),
            message("600", "x", 'ecp1 {"username":"no author id"}')
        ]
    ];
    const asked = [];
    const mirror = await collect(async before => {
        asked.push(before);
        return pages.shift() ?? [];
    }, { now: new Date("2026-12-09T00:00:00Z"), delay: 0 });
    assert.deepEqual(asked, [undefined, "901"], "the second page starts before the first's oldest");
    assert.equal(mirror.version, 1);
    assert.equal(mirror.newest, "1000");
    assert.equal(mirror.updated, "2026-12-09T00:00:00.000Z");
    assert.deepEqual(mirror.profiles, [
        { author: "9", message: "1000", content: 'ecp1 {"username":"newest"}' },
        { author: "7", message: "700", content: 'Panda\n-# ||ecp2 {"username":"panda"}||', attachments: [{ filename: "a.png", url: "https://cdn.discordapp.com/a.png" }] }
    ]);
});

test("profiles are told from other messages", () => {
    assert.ok(isProfile('ecp1 {"bio":"hi"}'));
    assert.ok(isProfile('**Me**\n-# ||ecp2 {"bio":"hi"}||'));
    assert.ok(!isProfile("ecp1"));
    assert.ok(!isProfile("hello ecp1 {}"));
    assert.ok(!isProfile("ecp1 {}"), "nothing in it");
    assert.ok(!isProfile("ecp1 {broken"), "doesn't read");
    assert.ok(!isProfile(undefined));
});

test("an unreadable newer message doesn't hide an older profile", async () => {
    const pages = [[message("20", "9", "ecp1 {oops"), message("10", "9", 'ecp1 {"username":"kept"}')]];
    const mirror = await collect(async () => pages.shift() ?? [], { delay: 0 });
    assert.deepEqual(mirror.profiles.map(profile => profile.message), ["10"]);
});

test("messages without their text (no Message Content intent) publish nothing", async () => {
    const pages = [[message("20", "9", ""), message("10", "8", "")]];
    await assert.rejects(collect(async () => pages.shift() ?? [], { delay: 0 }), /Message Content intent/);
});
