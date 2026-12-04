// Emoji Library: custom emojis fly past in messages and reactions and then are hard to find again. This keeps the ones
// you have seen, with their id, name, and whether they are animated, so the panel can show them as a gallery.

export default definePlugin({
    name: "Emoji Library",
    description: "Collects the custom emojis you see in messages and reactions into a searchable gallery.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "data",
    tags: ["popular"],
    settings: {
        limit: { type: "number", default: 800, min: 50, max: 5000, description: "How many emojis to keep" },
        guilds: { type: "boolean", default: true, description: "Include the emojis of every server you are in" }
    },
    stop() {
        if (this?._flush) this._flush(true);
    },
    start(ctx) {
        let emojis = ctx.storage.get("emojis") ?? {};
        let seen = 0;
        const flush = force => {
            if (!seen && !force) return;
            seen = 0;
            ctx.storage.set("emojis", emojis);
            ctx.storage.set("count", Object.keys(emojis).length);
            ctx.storage.set("updatedAt", new Date().toISOString());
        };
        const add = (emoji, guildId) => {
            if (!emoji?.id) return;
            const entry = emojis[emoji.id] ?? { id: emoji.id, name: emoji.name ?? "emoji", animated: Boolean(emoji.animated), guildId: guildId ?? null, firstSeen: new Date().toISOString() };
            entry.name = emoji.name ?? entry.name;
            entry.animated = Boolean(emoji.animated ?? entry.animated);
            if (guildId) entry.guildId = guildId;
            entry.lastSeen = new Date().toISOString();
            emojis[emoji.id] = entry;
            seen += 1;
            const ids = Object.keys(emojis);
            if (ids.length > ctx.settings.limit) {
                ids.sort((a, b) => (emojis[a].lastSeen ?? "").localeCompare(emojis[b].lastSeen ?? ""));
                for (const id of ids.slice(0, ids.length - ctx.settings.limit)) delete emojis[id];
            }
        };
        const scan = (text, guildId) => {
            if (typeof text !== "string" || !text.includes("<")) return;
            const pattern = /<(a?):([\w~]+):(\d{5,})>/g;
            let match;
            while ((match = pattern.exec(text))) add({ id: match[3], name: match[2], animated: match[1] === "a" }, guildId);
        };
        ctx.gateway.on("MESSAGE_CREATE", message => {
            scan(message.content, message.guild_id);
            for (const embed of message.embeds ?? []) scan(embed.description ?? "", message.guild_id);
            if (seen >= 10) flush();
        });
        ctx.gateway.on("MESSAGE_REACTION_ADD", reaction => {
            if (reaction.emoji?.id) add(reaction.emoji, reaction.guild_id);
            if (seen >= 10) flush();
        });
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (ctx.settings.guilds) for (const emoji of guild.emojis ?? []) add(emoji, guild.id);
            if (seen >= 10) flush();
        });
        ctx.gateway.on("GUILD_EMOJIS_UPDATE", event => {
            if (ctx.settings.guilds) for (const emoji of event.emojis ?? []) add(emoji, event.guild_id);
            if (seen >= 10) flush();
        });
        this._flush = flush;
        ctx.log.info(`emoji library ready with ${Object.keys(emojis).length} emoji`);
    }
});
