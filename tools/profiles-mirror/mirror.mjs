// Copies each author's newest profile message from #profiles to profiles.json, because Phoenix plugins can't read a
// channel's history. Node 18+. Setup is in docs/PROFILES-MIRROR.md.
//   PROFILES_BOT_TOKEN=… node tools/profiles-mirror/mirror.mjs [out.json]

import { writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";

export const PROFILES_CHANNEL_ID = "1575191153672986694";
const API = "https://discord.com/api/v10";
// ms between pages, well inside Discord's rate limits
const PAGE_DELAY = 500;
// pages of 100 messages
const MOST_PAGES = 200;
const DATA_LINE = /\n-# \|\|ecp2 (\{[^\n]*\})\|\|$/;
const SNOWFLAKE = /^\d{1,25}$/;

/**
 * Whether the text is a profile in either Endcord format with a non-empty JSON object as its data. Unreadable ones are
 * skipped, as Endcord does, so they never hide an older readable one. The plugin checks the fields itself.
 */
export const isProfile = content => {
    if (typeof content !== "string" || content.length > 4000) return false;
    const json = content.startsWith("ecp1 ") ? content.slice(5) : DATA_LINE.exec(content)?.[1];
    if (json === undefined) return false;
    try {
        const data = JSON.parse(json);
        return Boolean(data) && typeof data === "object" && !Array.isArray(data) && Object.keys(data).length > 0;
    } catch {
        return false;
    }
};

const newer = (a, b) => (a.length !== b.length ? a.length > b.length : a > b);

/**
 * Reads the whole channel through `page(before)`, which returns messages older than `before`, newest first (the newest
 * page when `before` is undefined), and keeps each author's newest profile message.
 */
export async function collect(page, { channel = PROFILES_CHANNEL_ID, now = new Date(), delay = PAGE_DELAY } = {}) {
    const byAuthor = new Map();
    let newest = null;
    let before;
    let seen = 0;
    let withText = 0;
    for (let count = 0; count < MOST_PAGES; count++) {
        const messages = await page(before);
        if (!Array.isArray(messages) || messages.length === 0) break;
        for (const message of messages) {
            const id = String(message?.id ?? "");
            const author = String(message?.author?.id ?? "");
            if (!SNOWFLAKE.test(id) || !SNOWFLAKE.test(author)) continue;
            if (newest === null || newer(id, newest)) newest = id;
            seen++;
            if (message.content) withText++;
            if (!isProfile(message.content)) continue;
            const kept = byAuthor.get(author);
            if (kept && !newer(id, kept.message)) continue;
            const attachments = (Array.isArray(message.attachments) ? message.attachments : [])
                .filter(file => typeof file?.filename === "string" && typeof file?.url === "string")
                .map(file => ({ filename: file.filename, url: file.url }));
            byAuthor.set(author, { author, message: id, content: message.content, ...(attachments.length ? { attachments } : {}) });
        }
        if (messages.length < 100) break;
        before = messages.reduce((oldest, message) => (newer(oldest, String(message.id)) ? String(message.id) : oldest), String(messages[0].id));
        if (delay) await new Promise(resolve => setTimeout(resolve, delay));
    }
    // Without the Message Content intent every message comes without text, and every profile would look deleted
    if (seen > 0 && withText === 0) throw new Error("the channel's messages came without their text: turn on the bot's Message Content intent");
    const profiles = [...byAuthor.values()].sort((a, b) => (newer(a.message, b.message) ? -1 : 1));
    return { version: 1, channel, updated: now.toISOString(), newest, profiles };
}

// Pages of the channel as a bot, retrying after a 429
function botPages(token, channel) {
    return async function page(before) {
        const query = new URLSearchParams({ limit: "100" });
        if (before) query.set("before", before);
        for (let attempt = 0; attempt < 5; attempt++) {
            const response = await fetch(`${API}/channels/${channel}/messages?${query}`, {
                headers: { Authorization: `Bot ${token}`, "User-Agent": "DiscordBot (https://github.com/Endcord/EndcordPhoenix, 1.0) profiles-mirror" }
            });
            if (response.status === 429) {
                const body = await response.json().catch(() => ({}));
                const wait = Math.max(1, Number(body.retry_after) || 1);
                await new Promise(resolve => setTimeout(resolve, wait * 1000 + 250));
                continue;
            }
            if (!response.ok) throw new Error(`Discord answered ${response.status} for the channel's messages: ${await response.text()}`);
            return response.json();
        }
        throw new Error("Discord kept asking to slow down");
    };
}

async function main() {
    const token = process.env.PROFILES_BOT_TOKEN;
    if (!token) {
        console.error("PROFILES_BOT_TOKEN isn't set: the bot's token, from Discord's developer portal");
        process.exit(2);
    }
    const out = process.argv[2] ?? "profiles.json";
    const channel = process.env.PROFILES_CHANNEL_ID || PROFILES_CHANNEL_ID;
    const mirror = await collect(botPages(token, channel), { channel });
    if (mirror.profiles.length === 0) {
        // Far likelier a missing permission or intent than an empty channel, so keep the last copy
        throw new Error("no profile came back: check the bot's permissions in #profiles and its Message Content intent");
    }
    await writeFile(out, `${JSON.stringify(mirror, null, 1)}\n`);
    console.log(`${mirror.profiles.length} profiles written to ${out}`);
}

if (import.meta.url === pathToFileURL(process.argv[1] ?? "").href) {
    main().catch(error => {
        console.error(error.message ?? error);
        process.exit(1);
    });
}
