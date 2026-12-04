// Bulk Delete Logger: a bulk delete is a single frame with a list of message ids. This keeps the count, the channel, and
// the ids before any other plugin rewrites the event.

export default definePlugin({
    name: "Bulk Delete Logger",
    description: "Records bulk message deletions with the channel and the deleted message ids.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "messages",
    tags: [],
    settings: {
        toast: { type: "boolean", default: false, description: "Notify when a bulk delete happens" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many bulk deletes to keep" }
    },
    start(ctx) {
        const channels = new Map();
        ctx.gateway.on("GUILD_CREATE", guild => {
            for (const channel of guild.channels ?? []) channels.set(channel.id, channel.name ?? channel.id);
        });
        ctx.gateway.on("CHANNEL_CREATE", channel => {
            if (channel?.id) channels.set(channel.id, channel.name ?? channel.id);
        });
        ctx.gateway.intercept("MESSAGE_DELETE_BULK", bulk => {
            const ids = Array.isArray(bulk?.ids) ? bulk.ids : [];
            if (!ids.length) return;
            const channel = channels.get(bulk.channel_id) ?? bulk.channel_id;
            if (ctx.settings.toast) ctx.ui.toast(`${ids.length} messages deleted in #${channel}`);
            const list = ctx.storage.get("batches") ?? [];
            list.push({ channelId: bulk.channel_id ?? null, channel, guildId: bulk.guild_id ?? null, count: ids.length, ids, at: new Date().toISOString() });
            ctx.storage.set("batches", list.slice(-ctx.settings.history));
        });
    }
});
