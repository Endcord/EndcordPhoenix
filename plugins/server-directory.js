// Server Directory: keeps the server and channel names the client already received, so the panel can show a readable
// directory and other views can resolve an id to a name.

export default definePlugin({
    name: "Server Directory",
    description: "Builds a local directory of your servers and channels from the guild data the client loads.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "data",
    tags: [],
    settings: {
        channels: { type: "boolean", default: true, description: "Keep the channel list for each server" },
        roles: { type: "boolean", default: false, description: "Keep role names too" },
        limit: { type: "number", default: 200, min: 10, max: 1000, description: "How many servers to keep" }
    },
    stop() {
        if (this?._flush) this._flush(true);
    },
    start(ctx) {
        let guilds = ctx.storage.get("guilds") ?? {};
        let dirty = 0;
        const flush = force => {
            if (!dirty && !force) return;
            dirty = 0;
            ctx.storage.set("guilds", guilds);
            ctx.storage.set("updatedAt", new Date().toISOString());
        };
        const trim = () => {
            const ids = Object.keys(guilds);
            if (ids.length <= ctx.settings.limit) return;
            ids.sort((a, b) => (guilds[a].seenAt ?? "").localeCompare(guilds[b].seenAt ?? ""));
            for (const id of ids.slice(0, ids.length - ctx.settings.limit)) delete guilds[id];
        };
        const save = guild => {
            if (!guild?.id) return;
            const entry = guilds[guild.id] ?? { id: guild.id, channels: [] };
            entry.name = guild.name ?? entry.name ?? guild.id;
            entry.icon = guild.icon ?? entry.icon ?? null;
            entry.memberCount = guild.member_count ?? entry.memberCount ?? null;
            entry.ownerId = guild.owner_id ?? entry.ownerId ?? null;
            entry.seenAt = new Date().toISOString();
            if (ctx.settings.channels && Array.isArray(guild.channels)) {
                entry.channels = guild.channels
                    .filter(channel => channel && channel.id)
                    .map(channel => ({ id: channel.id, name: channel.name ?? null, type: channel.type ?? null, parentId: channel.parent_id ?? null, position: channel.position ?? 0, nsfw: Boolean(channel.nsfw) }));
            }
            if (ctx.settings.roles && Array.isArray(guild.roles)) {
                entry.roles = guild.roles.map(role => ({ id: role.id, name: role.name ?? null, color: role.color ?? 0, position: role.position ?? 0 }));
            }
            guilds[guild.id] = entry;
            trim();
            dirty += 1;
            if (dirty >= 5) flush();
        };
        ctx.gateway.on("GUILD_CREATE", save);
        ctx.gateway.on("GUILD_UPDATE", guild => {
            const entry = guilds[guild.id];
            if (!entry) return;
            if (guild.name) entry.name = guild.name;
            if (guild.icon !== undefined) entry.icon = guild.icon;
            if (guild.member_count !== undefined) entry.memberCount = guild.member_count;
            entry.seenAt = new Date().toISOString();
            dirty += 1;
            if (dirty >= 5) flush();
        });
        ctx.gateway.on("GUILD_DELETE", guild => {
            if (guild?.id && guilds[guild.id]) {
                delete guilds[guild.id];
                dirty += 1;
            }
        });
        const channelIn = (channelId, update) => {
            for (const entry of Object.values(guilds)) {
                const channel = entry.channels?.find(item => item.id === channelId);
                if (!channel) continue;
                update(channel, entry);
                dirty += 1;
                if (dirty >= 5) flush();
                return;
            }
        };
        ctx.gateway.on("CHANNEL_CREATE", channel => {
            if (!channel?.guild_id || !guilds[channel.guild_id]) return;
            const entry = guilds[channel.guild_id];
            entry.channels ??= [];
            if (!entry.channels.some(item => item.id === channel.id)) {
                entry.channels.push({ id: channel.id, name: channel.name ?? null, type: channel.type ?? null, parentId: channel.parent_id ?? null, position: channel.position ?? 0, nsfw: Boolean(channel.nsfw) });
                dirty += 1;
            }
        });
        ctx.gateway.on("CHANNEL_UPDATE", channel => channelIn(channel.id, item => { item.name = channel.name ?? item.name; item.parentId = channel.parent_id ?? item.parentId; }));
        ctx.gateway.on("CHANNEL_DELETE", channel => {
            const entry = channel.guild_id ? guilds[channel.guild_id] : null;
            if (entry?.channels) {
                entry.channels = entry.channels.filter(item => item.id !== channel.id);
                dirty += 1;
            }
        });
        this._flush = flush;
        ctx.log.info(`directory ready with ${Object.keys(guilds).length} server(s)`);
    }
});
