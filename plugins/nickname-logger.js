// Nickname Logger: a server nickname is per-server, so this keeps the guild id with each change and shows the old name.

export default definePlugin({
    name: "Nickname Logger",
    description: "Notifies you when someone's server nickname changes, and keeps the previous nickname.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: [],
    settings: {
        toast: { type: "boolean", default: true, description: "Notify when a nickname changes" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many nickname changes to keep" }
    },
    start(ctx) {
        const nicks = new Map();
        const key = (guildId, userId) => `${guildId}:${userId}`;
        const remember = (guildId, member) => {
            if (!guildId || !member?.user?.id) return;
            nicks.set(key(guildId, member.user.id), member.nick ?? null);
            while (nicks.size > 8000) nicks.delete(nicks.keys().next().value);
        };
        ctx.gateway.on("GUILD_CREATE", guild => {
            for (const member of guild.members ?? []) remember(guild.id, member);
        });
        ctx.gateway.on("GUILD_MEMBER_ADD", member => remember(member.guild_id, member));
        ctx.gateway.on("GUILD_MEMBER_UPDATE", member => {
            const id = key(member.guild_id, member.user?.id);
            const before = nicks.get(id);
            const next = member.nick ?? null;
            nicks.set(id, next);
            if (before === undefined || before === next) return;
            const name = member.user?.global_name || member.user?.username || member.user?.id;
            if (ctx.settings.toast) ctx.ui.toast(`${name} is now “${next || "no nickname"}” (was “${before || "no nickname"}”)`);
            const list = ctx.storage.get("changes") ?? [];
            list.push({ guildId: member.guild_id, userId: member.user?.id ?? null, username: name, before, after: next, at: new Date().toISOString() });
            ctx.storage.set("changes", list.slice(-ctx.settings.history));
        });
    }
});
