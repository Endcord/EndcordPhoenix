// Message Search: a local index of the messages Discord has sent this session, searchable from the panel. It never asks
// Discord for history and never leaves the machine.

export default definePlugin({
    name: "Message Search",
    description: "Keeps a local index of the messages you receive, in its data file in Endcord's folder.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "data",
    tags: ["new"],
    settings: {
        limit: { type: "number", default: 4000, min: 200, max: 20000, description: "How many messages to keep in the index" },
        ignoreBots: { type: "boolean", default: true, description: "Leave bot messages out of the index" },
        short: { type: "number", default: 1, min: 1, max: 50, description: "Skip messages shorter than this many characters" }
    },
    stop() {
        if (this?._flush) this._flush(true);
    },
    start(ctx) {
        let index = ctx.storage.get("messages") ?? [];
        let dirty = 0;
        const flush = force => {
            if (!dirty && !force) return;
            dirty = 0;
            ctx.storage.set("messages", index);
            ctx.storage.set("updatedAt", new Date().toISOString());
        };
        const trimmed = text => String(text ?? "").replace(/\s+/g, " ").trim();
        const upsert = (message, kind) => {
            if (!message?.id) return;
            const content = trimmed(message.content);
            if (content.length < ctx.settings.short) return;
            if (ctx.settings.ignoreBots && message.author?.bot) return;
            const entry = {
                id: message.id,
                channelId: message.channel_id ?? null,
                guildId: message.guild_id ?? null,
                authorId: message.author?.id ?? null,
                author: message.author?.global_name || message.author?.username || null,
                content: content.slice(0, 2000),
                at: message.timestamp ?? new Date().toISOString(),
                edited: kind === "edit"
            };
            const at = index.findIndex(item => item.id === message.id);
            if (at >= 0) index[at] = entry;
            else index.push(entry);
            if (index.length > ctx.settings.limit) index = index.slice(-ctx.settings.limit);
            dirty += 1;
            if (dirty >= 15) flush();
        };
        ctx.gateway.on("MESSAGE_CREATE", message => upsert(message, "create"));
        ctx.gateway.on("MESSAGE_UPDATE", message => {
            if (typeof message.content !== "string") return;
            upsert(message, "edit");
        });
        ctx.gateway.on("MESSAGE_DELETE", deletion => {
            const at = index.findIndex(item => item.id === deletion.id);
            if (at >= 0) {
                index[at].deleted = true;
                index[at].deletedAt = new Date().toISOString();
                dirty += 1;
            }
        });
        this._flush = flush;
        ctx.log.info(`message index ready with ${index.length} message(s)`);
    }
});
