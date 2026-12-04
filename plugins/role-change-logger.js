// Role Change Logger: a member's role list is part of every GUILD_MEMBER_UPDATE. By keeping the previous list, this shows
// exactly which roles were added and removed, with their names.

export default definePlugin({
    name: "Role Change Logger",
    description: "Tells you when a member gains or loses a role, using the role's name instead of its id.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: [],
    settings: {
        toast: { type: "boolean", default: false, description: "Notify when a role changes" },
        history: { type: "number", default: 300, min: 20, max: 2000, description: "How many role changes to keep" }
    },
    start(ctx) {
        const guilds = new Map();
        const roles = new Map();
        const members = new Map();
        const key = (guildId, userId) => `${guildId}:${userId}`;
        const roleName = (guildId, roleId) => roles.get(`${guildId}:${roleId}`) ?? roleId;
        const rememberRoles = guild => {
            if (!guild?.id) return;
            for (const role of guild.roles ?? []) roles.set(`${guild.id}:${role.id}`, role.name ?? role.id);
        };
        const rememberMember = (guildId, member) => {
            if (guildId && member?.user?.id) members.set(key(guildId, member.user.id), [...(member.roles ?? [])]);
        };
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (!guild?.id) return;
            guilds.set(guild.id, guild.name ?? guild.id);
            rememberRoles(guild);
            for (const member of guild.members ?? []) rememberMember(guild.id, member);
        });
        ctx.gateway.on("GUILD_ROLE_CREATE", event => {
            if (event.role?.id) roles.set(`${event.guild_id}:${event.role.id}`, event.role.name ?? event.role.id);
        });
        ctx.gateway.on("GUILD_ROLE_UPDATE", event => {
            if (event.role?.id) roles.set(`${event.guild_id}:${event.role.id}`, event.role.name ?? event.role.id);
        });
        ctx.gateway.on("GUILD_ROLE_DELETE", event => {
            roles.delete(`${event.guild_id}:${event.role_id}`);
        });
        ctx.gateway.on("GUILD_MEMBER_ADD", member => rememberMember(member.guild_id, member));
        ctx.gateway.on("GUILD_MEMBER_UPDATE", member => {
            const id = member.user?.id;
            if (!member.guild_id || !id) return;
            const k = key(member.guild_id, id);
            const before = members.get(k);
            const after = [...(member.roles ?? [])];
            members.set(k, after);
            if (!before) return;
            const added = after.filter(role => !before.includes(role));
            const removed = before.filter(role => !after.includes(role));
            if (!added.length && !removed.length) return;
            const name = member.user.global_name || member.user.username || id;
            const guild = guilds.get(member.guild_id) ?? member.guild_id;
            const parts = [];
            if (added.length) parts.push(`+${added.map(role => roleName(member.guild_id, role)).join(", +")}`);
            if (removed.length) parts.push(`-${removed.map(role => roleName(member.guild_id, role)).join(", -")}`);
            if (ctx.settings.toast) ctx.ui.toast(`${name} in ${guild}: ${parts.join(" ")}`);
            const list = ctx.storage.get("changes") ?? [];
            list.push({ guildId: member.guild_id, guild, userId: id, username: name, added: added.map(role => roleName(member.guild_id, role)), removed: removed.map(role => roleName(member.guild_id, role)), at: new Date().toISOString() });
            ctx.storage.set("changes", list.slice(-ctx.settings.history));
        });
    }
});
