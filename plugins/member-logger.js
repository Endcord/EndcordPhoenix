// Member Logger: joins and leaves, with the account's age and whether it is a bot. It reads guild member events and keeps
// the server name from GUILD_CREATE so the panel is readable.

export default definePlugin({
    name: "Member Logger",
    description: "Keeps a history of who joins and leaves your servers, with the account's age and bot flag.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["popular"],
    settings: {
        joins: { type: "boolean", default: true, description: "Record members joining" },
        leaves: { type: "boolean", default: true, description: "Record members leaving" },
        ignoreBots: { type: "boolean", default: false, description: "Leave bots out of the history" },
        toast: { type: "boolean", default: false, description: "Notify for joins and leaves" },
        history: { type: "number", default: 300, min: 20, max: 2000, description: "How many entries to keep" }
    },
    start(ctx) {
        const guilds = new Map();
        const accountAge = user => {
            if (!user?.id) return null;
            try {
                const at = Number((BigInt(user.id) >> 22n) + 1420070400000n);
                return Number.isFinite(at) ? Math.max(0, Math.floor((Date.now() - at) / 86400000)) : null;
            } catch {
                return null;
            }
        };
        const add = (kind, member, guildId) => {
            const user = member.user ?? member;
            if (!user?.id) return;
            if (ctx.settings.ignoreBots && user.bot) return;
            const name = user.global_name || user.username || user.id;
            const guildName = guilds.get(guildId) ?? guildId;
            if (ctx.settings.toast) ctx.ui.toast(`${name} ${kind === "join" ? "joined" : "left"} ${guildName}`);
            const list = ctx.storage.get("members") ?? [];
            list.push({ kind, guildId, guild: guildName, userId: user.id, username: name, bot: Boolean(user.bot), accountAgeDays: accountAge(user), at: new Date().toISOString() });
            ctx.storage.set("members", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("GUILD_CREATE", guild => {
            guilds.set(guild.id, guild.name ?? guild.id);
        });
        ctx.gateway.on("GUILD_MEMBER_ADD", member => {
            if (ctx.settings.joins) add("join", member, member.guild_id);
        });
        ctx.gateway.on("GUILD_MEMBER_REMOVE", member => {
            if (ctx.settings.leaves) add("leave", member, member.guild_id);
        });
    }
});
