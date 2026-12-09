// The profiles mirror: a public copy of #profiles on the Endcord server, so CustomProfile on Phoenix can show every
// shared profile, not only the ones Discord happened to send while it was running. Phoenix gives plugins no way to read
// a channel's history; this reads it with a bot of the server's and writes what the plugin needs to profiles.json.
//
// Only profile messages go in (written by CustomProfile: "ecp1 " and JSON, or Endcord's spoiler format), the newest one
// of each author, as the channel has them: the author's id, the message's id, its text and its files' names and
// addresses. The plugin checks each with Endcord's own rules, exactly as it checks a message Discord sends it.
//
//   PROFILES_BOT_TOKEN=… node tools/profiles-mirror/mirror.mjs [out.json]
//
// Needs Node 18 or later (fetch). The bot needs View Channel and Read Message History in #profiles, and the Message
// Content intent (Discord's developer portal, the bot's page) so messages come with their text. See
// docs/PROFILES-MIRROR.md.

import { writeFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";

export const PROFILES_CHANNEL_ID = "1575191153672986694";
const API = "https://discord.com/api/v10";
/** Between pages, to stay well inside Discord's limits */
const PAGE_DELAY = 500;
/** At most this many pages of 100 messages */
const MOST_PAGES = 200;
const DATA_LINE = /\n-# \|\|ecp2 (\{[^\n]*\})\|\|$/;
const SNOWFLAKE = /^\d{1,25}$/;

/**
 * Whether a message's text is a shared profile, in either of Endcord's formats: its data has to read as a JSON object
 * with something in it, so a newer message that doesn't read never hides an older one that does (Endcord skips those
 * too). The plugin checks the fields themselves, as it checks every message.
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
 * Reads the whole channel through `page(before)` (a page of messages, newest first, older than `before`; the newest
 * page with none) and keeps the newest profile message of each author. Returns the mirror.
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
    // Discord sends a bot messages without their text when its Message Content intent is off: every profile would look
    // deleted, so nothing is published
    if (seen > 0 && withText === 0) throw new Error("the channel's messages came without their text: turn on the bot's Message Content intent");
    const profiles = [...byAuthor.values()].sort((a, b) => (newer(a.message, b.message) ? -1 : 1));
    return { version: 1, channel, updated: now.toISOString(), newest, profiles };
}

/** A page of the channel through Discord's API, as a bot; waits and tries again when Discord says to slow down */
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
        // No profile at all is far likelier a missing permission or intent than an empty channel: keep the last copy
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
