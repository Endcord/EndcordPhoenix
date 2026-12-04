// Suspicious Links: punycode lookalikes, raw IP addresses, shorteners, and discord-lookalike domains are the shapes a scam
// link takes. This marks them in the message and, if you want, removes the link text entirely.

export default definePlugin({
    name: "Suspicious Links",
    description: "Marks or blocks links that use punycode, raw IP addresses, shorteners, or a lookalike Discord domain.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "privacy",
    tags: [],
    settings: {
        block: { type: "boolean", default: false, description: "Replace a suspicious link with a warning instead of marking it" },
        punycode: { type: "boolean", default: true, description: "Mark punycode domains (xn--)" },
        ip: { type: "boolean", default: true, description: "Mark links to raw IP addresses" },
        shorteners: { type: "boolean", default: true, description: "Mark common link shorteners" },
        lookalikes: { type: "boolean", default: true, description: "Mark domains that imitate discord.com or discord.gg" },
        notify: { type: "boolean", default: true, description: "Keep a history of what was found" }
    },
    start(ctx) {
        const SHORTENERS = new Set(["bit.ly", "tinyurl.com", "t.co", "goo.gl", "is.gd", "cutt.ly", "rb.gy", "ow.ly", "shorturl.at", "discord.gg"]);
        const DISCORD = new Set(["discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discordstatus.com"]);
        const rules = url => {
            let host = "";
            try {
                host = new URL(url).hostname.toLowerCase();
            } catch {
                return ["unparseable"];
            }
            const hits = [];
            if (ctx.settings.punycode && host.includes("xn--")) hits.push("punycode");
            if (ctx.settings.ip && /^\d{1,3}(?:\.\d{1,3}){3}$/.test(host)) hits.push("raw IP");
            if (ctx.settings.shorteners && SHORTENERS.has(host) && !host.endsWith("discord.gg")) hits.push("shortener");
            if (ctx.settings.lookalikes && !DISCORD.has(host) && /(^|\.)discord[-.]?(com|gg|app|net)\./.test(host)) hits.push("discord lookalike");
            return hits;
        };
        const filter = message => {
            if (typeof message.content !== "string" || !message.content.includes("://")) return;
            let hits = 0;
            const content = message.content.replace(/https?:\/\/[^\s<>()]+/gi, url => {
                const found = rules(url);
                if (!found.length) return url;
                hits += found.length;
                return ctx.settings.block ? `[blocked: ${found.join(", ")}]` : `⚠️ ${url} (${found.join(", ")})`;
            });
            if (!hits) return;
            if (ctx.settings.notify) {
                ctx.ui.toast(`Found ${hits} suspicious link${hits === 1 ? "" : "s"} in a message`);
                const list = ctx.storage.get("links") ?? [];
                list.push({ channelId: message.channel_id, author: message.author?.username ?? null, hits, at: new Date().toISOString() });
                ctx.storage.set("links", list.slice(-200));
            }
            return { ...message, content };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", filter);
        ctx.gateway.intercept("MESSAGE_UPDATE", filter);
    }
});
