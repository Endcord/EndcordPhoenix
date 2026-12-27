// "@someone" in a message you send becomes a mention of a random member this session has seen in that server, or of
// someone in the DM or group. Phoenix's chat box has no room for Endcord's autocomplete entry.

export default definePlugin({
    apiVersion: 2,
    name: "AtSomeone",
    description: "Mention a random member of the channel",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Fun"],
    permissions: ["gateway-read", "requests"],
    start(ctx) {
        // channel -> guild, guild -> member ids seen, DM channel -> recipient ids
        const channelGuild = new Map();
        const members = new Map();
        const recipients = new Map();
        const seen = (guildId, userId) => {
            if (!guildId || !userId) return;
            if (!members.has(guildId)) members.set(guildId, new Set());
            const set = members.get(guildId);
            set.add(String(userId));
            if (set.size > 5000) set.delete(set.values().next().value);
        };
        const learnGuild = guild => {
            for (const channel of [...(guild.channels ?? []), ...(guild.threads ?? [])]) channelGuild.set(String(channel.id), String(guild.id));
            for (const member of guild.members ?? []) seen(String(guild.id), member.user?.id);
        };
        ctx.gateway.on("READY", ready => {
            (ready.guilds ?? []).forEach(learnGuild);
            for (const channel of ready.private_channels ?? []) recipients.set(String(channel.id), (channel.recipient_ids ?? channel.recipients?.map(user => user.id) ?? []).map(String));
        });
        ctx.gateway.on("GUILD_CREATE", learnGuild);
        ctx.gateway.on("CHANNEL_CREATE", channel => {
            if (channel.guild_id) channelGuild.set(String(channel.id), String(channel.guild_id));
            else recipients.set(String(channel.id), (channel.recipients ?? []).map(user => String(user.id)));
        });
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (message.guild_id && message.channel_id) channelGuild.set(String(message.channel_id), String(message.guild_id));
            seen(message.guild_id, message.author?.id);
        });
        ctx.gateway.on("THREAD_CREATE", thread => {
            if (thread?.guild_id && thread.id) channelGuild.set(String(thread.id), String(thread.guild_id));
        });
        ctx.gateway.on("GUILD_MEMBER_ADD", member => seen(member.guild_id, member.user?.id));
        ctx.gateway.on("GUILD_MEMBERS_CHUNK", chunk => (chunk.members ?? []).forEach(member => seen(chunk.guild_id, member.user?.id)));
        ctx.gateway.on("GUILD_MEMBER_LIST_UPDATE", update => {
            for (const op of update.ops ?? []) for (const item of [...(op.items ?? []), ...(op.item ? [op.item] : [])]) seen(update.guild_id, item.member?.user?.id);
        });

        const randomUser = channelId => {
            const guildId = channelGuild.get(channelId);
            const pool = guildId ? [...(members.get(guildId) ?? [])] : (recipients.get(channelId) ?? []);
            return pool.length ? pool[Math.floor(pool.length * Math.random())] : null;
        };
        const handle = request => {
            const content = request.body?.content;
            if (!content?.includes("@someone")) return;
            const channelId = request.path.split("/")[2];
            const changed = content.replace(/@someone/g, () => {
                const user = randomUser(channelId);
                return user ? `<@${user}>` : "@someone";
            });
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, handle);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, handle);
    }
});
