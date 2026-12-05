// Message Stats: a local count of messages by day, channel, and author. It is deliberately small: no message text is kept,
// only counters, so it can run for months without turning into an archive.

export default definePlugin({
    name: "Message Stats",
    description: "Counts messages by day, channel, and author, in its data file in Endcord's folder.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "data",
    tags: ["popular"],
    settings: {
        ignoreBots: { type: "boolean", default: true, description: "Leave bot messages out of the counts" },
        days: { type: "number", default: 365, min: 7, max: 3650, description: "How many days of history to keep" },
        authors: { type: "number", default: 300, min: 20, max: 2000, description: "How many authors to track" },
        channels: { type: "number", default: 500, min: 20, max: 5000, description: "How many channels to track" }
    },
    stop() {
        if (this?._flush) this._flush(true);
    },
    start(ctx) {
        let stats = ctx.storage.get("stats") ?? { days: {}, channels: {}, authors: {}, total: 0, firstAt: null, lastAt: null };
        stats.days ??= {};
        stats.channels ??= {};
        stats.authors ??= {};
        stats.total ??= 0;
        let dirty = 0;
        const flush = force => {
            if (!dirty && !force) return;
            dirty = 0;
            const days = Object.keys(stats.days).sort();
            const cutoff = days.slice(-ctx.settings.days);
            const keptDays = {};
            for (const day of cutoff) keptDays[day] = stats.days[day];
            stats.days = keptDays;
            const cap = (object, limit) => {
                const ids = Object.keys(object);
                if (ids.length <= limit) return object;
                ids.sort((a, b) => (object[b].count ?? object[b]) - (object[a].count ?? object[a]));
                const out = {};
                for (const id of ids.slice(0, limit)) out[id] = object[id];
                return out;
            };
            stats.channels = cap(stats.channels, ctx.settings.channels);
            stats.authors = cap(stats.authors, ctx.settings.authors);
            ctx.storage.set("stats", stats);
            ctx.storage.set("updatedAt", new Date().toISOString());
        };
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (!message?.author || (ctx.settings.ignoreBots && message.author.bot)) return;
            const at = message.timestamp ? new Date(message.timestamp) : new Date();
            const day = Number.isNaN(at.getTime()) ? new Date().toISOString().slice(0, 10) : at.toISOString().slice(0, 10);
            const channel = message.channel_id ?? "unknown";
            const author = message.author.id ?? "unknown";
            stats.days[day] = (stats.days[day] ?? 0) + 1;
            stats.channels[channel] = stats.channels[channel] ?? { count: 0, guildId: message.guild_id ?? null };
            stats.channels[channel].count += 1;
            stats.authors[author] = stats.authors[author] ?? { count: 0, username: message.author.global_name || message.author.username || author, bot: Boolean(message.author.bot) };
            stats.authors[author].count += 1;
            stats.authors[author].username = message.author.global_name || message.author.username || stats.authors[author].username;
            stats.total += 1;
            stats.lastAt = new Date().toISOString();
            stats.firstAt ??= stats.lastAt;
            dirty += 1;
            if (dirty >= 10) flush();
        });
        this._flush = flush;
        ctx.log.info(`message stats ready with ${stats.total} message(s) counted`);
    }
});
