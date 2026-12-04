// Edit Tracker: keeps the text a message had before each edit and shows the trail in the panel. Message Logger can put
// the note under the message on screen; this one is the quiet archive that survives a restart.

export default definePlugin({
    name: "Edit Tracker",
    description: "Stores every edit of a message so the earlier text is never lost, and keeps a searchable trail.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "messages",
    tags: [],
    settings: {
        remember: { type: "number", default: 1500, min: 100, max: 10000, description: "How many recent messages to watch for edits" },
        keep: { type: "number", default: 400, min: 20, max: 3000, description: "How many edited messages to keep in the archive" }
    },
    start(ctx) {
        const seen = new Map();
        const trail = new Map();
        const archive = () => ctx.storage.get("edits") ?? [];
        let me = null;

        const leftAlone = message => {
            if (!message?.author) return true;
            if (message.author.bot) return true;
            me ??= ctx.discord.me();
            return Boolean(me && message.author.id === me.id);
        };
        const remember = message => {
            seen.delete(message.id);
            seen.set(message.id, { author: message.author, channelId: message.channel_id, guildId: message.guild_id ?? null, content: message.content, timestamp: message.timestamp });
            while (seen.size > ctx.settings.remember) {
                const oldest = seen.keys().next().value;
                seen.delete(oldest);
                trail.delete(oldest);
            }
        };
        ctx.gateway.on("MESSAGE_CREATE", remember);
        ctx.gateway.on("MESSAGE_UPDATE", update => {
            const before = seen.get(update.id);
            if (!before) {
                if (update.author) remember(update);
                return;
            }
            if (update.content === undefined || update.content === before.content) {
                if (update.content !== undefined) before.content = update.content;
                return;
            }
            const versions = [...(trail.get(update.id) ?? []), before.content];
            trail.set(update.id, versions);
            before.content = update.content;
            if (leftAlone(before)) return;
            const list = archive();
            const existing = list.find(item => item.id === update.id);
            const entry = {
                id: update.id,
                channelId: before.channelId,
                guildId: before.guildId,
                author: { id: before.author.id, username: before.author.username },
                at: new Date().toISOString(),
                versions: versions.slice(-10),
                latest: update.content
            };
            if (existing) Object.assign(existing, entry);
            else list.push(entry);
            ctx.storage.set("edits", list.slice(-ctx.settings.keep));
            ctx.log.info(`edit by ${before.author.username} in ${before.channelId}`);
        });
    }
});
