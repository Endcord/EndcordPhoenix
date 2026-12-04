// Keyword Notifier: a word or phrase you care about shows up in a notification and in the panel's recent matches, without
// hiding the message. Keyword Filter is the one that hides things.

export default definePlugin({
    name: "Keyword Notifier",
    description: "Notifies you when a message contains a word or phrase you care about, and keeps the matches.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["popular"],
    settings: {
        words: { type: "string", default: "", description: "Words or phrases to watch, one per line or separated by commas" },
        caseSensitive: { type: "boolean", default: false, description: "Tell upper and lower case apart" },
        ignoreBots: { type: "boolean", default: true, description: "Leave messages from bots alone" },
        ignoreSelf: { type: "boolean", default: true, description: "Never alert on your own messages" },
        content: { type: "boolean", default: true, description: "Put a short piece of the message in the notification" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many matches to keep" }
    },
    start(ctx) {
        let me = null;
        const words = () => ctx.settings.words.split(/[\n,]/).map(word => word.trim()).filter(Boolean).slice(0, 100);
        const leftAlone = message => {
            if (!message?.author) return true;
            if (ctx.settings.ignoreBots && message.author.bot) return true;
            me ??= ctx.discord.me();
            return Boolean(ctx.settings.ignoreSelf && me && message.author.id === me.id);
        };
        const snippet = text => String(text ?? "").replace(/\s+/g, " ").trim().slice(0, 120);
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (leftAlone(message) || typeof message.content !== "string") return;
            const haystack = ctx.settings.caseSensitive ? message.content : message.content.toLowerCase();
            const hit = words().find(word => haystack.includes(ctx.settings.caseSensitive ? word : word.toLowerCase()));
            if (!hit) return;
            const author = message.author.global_name || message.author.username;
            const where = message.guild_id ? "server" : "DM";
            const detail = ctx.settings.content ? `: ${snippet(message.content)}` : "";
            ctx.ui.toast(`“${hit}” from ${author} (${where})${detail}`);
            const matches = ctx.storage.get("matches") ?? [];
            matches.push({ word: hit, author: { id: message.author.id, username: author }, channelId: message.channel_id, guildId: message.guild_id ?? null, content: snippet(message.content), at: new Date().toISOString() });
            ctx.storage.set("matches", matches.slice(-ctx.settings.history));
        });
    }
});
