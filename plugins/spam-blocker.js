// Spam Blocker: a burst of identical messages from one account is noise, not conversation. This drops the extras before
// they reach the client. The first message always gets through.

export default definePlugin({
    name: "Spam Blocker",
    description: "Drops repeated messages sent in quick succession from the same account.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "filters",
    tags: ["popular"],
    settings: {
        repeat: { type: "number", default: 3, min: 2, max: 20, description: "How many identical messages are allowed in the window" },
        seconds: { type: "number", default: 8, min: 1, max: 120, description: "The window, in seconds" },
        identicalOnly: { type: "boolean", default: true, description: "Only count messages with exactly the same text" },
        ignoreBots: { type: "boolean", default: false, description: "Leave bots alone" },
        notify: { type: "boolean", default: false, description: "Log each dropped message" }
    },
    start(ctx) {
        const me = ctx.discord.me();
        const recent = new Map();
        const keyOf = message => `${message.channel_id}:${message.author?.id}`;
        const textOf = message => (message.content ?? "").trim();
        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            if (!message?.author) return;
            if (ctx.settings.ignoreBots && message.author.bot) return;
            if (me && message.author.id === me.id) return;
            const key = keyOf(message);
            const now = Date.now();
            const windowMs = ctx.settings.seconds * 1000;
            const list = (recent.get(key) ?? []).filter(entry => now - entry.at <= windowMs);
            const text = textOf(message);
            const matching = ctx.settings.identicalOnly ? list.filter(entry => entry.text === text) : list;
            const duplicate = matching.length >= ctx.settings.repeat - 1;
            list.push({ at: now, text });
            recent.set(key, list.slice(-50));
            while (recent.size > 500) recent.delete(recent.keys().next().value);
            if (!duplicate) return;
            if (ctx.settings.notify) ctx.log.info(`dropped a repeated message from ${message.author.username} in ${message.channel_id}`);
            return null;
        });
    }
});
