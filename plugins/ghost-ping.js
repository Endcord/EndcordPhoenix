// Ghost Ping Detector: a mention that is deleted or edited out before you see it is still a ping. This notices the
// mention when it arrives, and reports it when the message is removed or its text loses the mention.

export default definePlugin({
    name: "Ghost Ping Detector",
    description: "Reports @mentions and @everyone pings that are deleted or edited out a moment later.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["popular"],
    settings: {
        everyone: { type: "boolean", default: true, description: "Count @everyone and @here as a ping" },
        edits: { type: "boolean", default: true, description: "Also report a mention that was edited out" },
        ignoreBots: { type: "boolean", default: true, description: "Leave pings from bots alone" },
        content: { type: "boolean", default: true, description: "Put a short piece of the message in the report" },
        history: { type: "number", default: 100, min: 10, max: 1000, description: "How many ghost pings to keep" },
        remember: { type: "number", default: 600, min: 50, max: 5000, description: "How many recent messages to watch" }
    },
    start(ctx) {
        const watched = new Map();
        const snippet = text => String(text ?? "").replace(/\s+/g, " ").trim().slice(0, 120) || "(no text)";
        const pinged = (message, me) => {
            if (!message) return false;
            if (message.mention_everyone && ctx.settings.everyone) return true;
            return Boolean(me && Array.isArray(message.mentions) && message.mentions.some(user => user.id === me.id));
        };
        const report = (message, how) => {
            const author = message.author?.global_name || message.author?.username || "someone";
            const detail = ctx.settings.content ? `: ${snippet(message.content)}` : "";
            ctx.ui.toast(`Ghost ping ${how} by ${author}${detail}`);
            const list = ctx.storage.get("ghosts") ?? [];
            list.push({
                author: { id: message.author?.id ?? null, username: author },
                channelId: message.channelId ?? message.channel_id,
                guildId: message.guildId ?? message.guild_id ?? null,
                content: snippet(message.content),
                how,
                at: new Date().toISOString()
            });
            ctx.storage.set("ghosts", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (!message?.author || (ctx.settings.ignoreBots && message.author.bot)) return;
            const me = ctx.discord.me();
            if (me && message.author.id === me.id) return;
            if (!pinged(message, me)) return;
            watched.delete(message.id);
            watched.set(message.id, {
                id: message.id,
                author: message.author,
                channelId: message.channel_id,
                guildId: message.guild_id ?? null,
                content: message.content,
                mentions: Array.isArray(message.mentions) ? message.mentions.map(user => user.id) : [],
                everyone: Boolean(message.mention_everyone)
            });
            while (watched.size > ctx.settings.remember) watched.delete(watched.keys().next().value);
        });
        ctx.gateway.on("MESSAGE_UPDATE", update => {
            if (!ctx.settings.edits) return;
            const before = watched.get(update.id);
            if (!before) return;
            const me = ctx.discord.me();
            const stillEveryone = Boolean(update.mention_everyone) && ctx.settings.everyone;
            const stillMe = Boolean(me && Array.isArray(update.mentions) && update.mentions.some(user => user.id === me.id));
            const hadEveryone = before.everyone && ctx.settings.everyone;
            const hadMe = Boolean(me && before.mentions.includes(me.id));
            if (typeof update.content !== "string") return;
            if ((hadEveryone && !stillEveryone) || (hadMe && !stillMe)) {
                report(before, "edited out");
                watched.delete(update.id);
                return;
            }
            before.content = update.content;
            before.mentions = Array.isArray(update.mentions) ? update.mentions.map(user => user.id) : before.mentions;
            before.everyone = Boolean(update.mention_everyone);
        });
        ctx.gateway.on("MESSAGE_DELETE", deletion => {
            const before = watched.get(deletion.id);
            if (!before) return;
            watched.delete(deletion.id);
            report(before, "deleted");
        });
        ctx.gateway.on("MESSAGE_DELETE_BULK", bulk => {
            for (const id of bulk.ids ?? []) {
                const before = watched.get(id);
                if (!before) continue;
                watched.delete(id);
                report(before, "deleted in a bulk delete");
            }
        });
    }
});
