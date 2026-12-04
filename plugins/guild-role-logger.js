// Guild Role Logger: role creation, deletion and permission changes at the server level. It keeps a field-level diff so a
// rename and a permission change are distinguishable.

export default definePlugin({
    name: "Guild Role Logger",
    description: "Keeps a history of roles created, deleted, renamed, recoloured, and changed in your servers.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: [],
    settings: {
        toast: { type: "boolean", default: false, description: "Notify when a role changes" },
        permissions: { type: "boolean", default: true, description: "Include permission value changes" },
        history: { type: "number", default: 250, min: 20, max: 2000, description: "How many role changes to keep" }
    },
    start(ctx) {
        const guilds = new Map();
        const roles = new Map();
        const snapshot = role => ({ name: role.name ?? null, color: role.color ?? null, permissions: role.permissions ?? null, hoist: Boolean(role.hoist), mentionable: Boolean(role.mentionable) });
        const add = (kind, event, before, after) => {
            const guild = guilds.get(event.guild_id) ?? event.guild_id ?? "a server";
            const role = after ?? before ?? event.role ?? {};
            const changed = [];
            if (before && after) {
                for (const field of ["name", "color", "hoist", "mentionable"]) {
                    if (before[field] !== after[field]) changed.push(field);
                }
                if (ctx.settings.permissions && before.permissions !== after.permissions) changed.push("permissions");
            }
            if (ctx.settings.toast) ctx.ui.toast(`Role “${role.name ?? event.role_id}” ${kind} in ${guild}`);
            const list = ctx.storage.get("roles") ?? [];
            list.push({ kind, guildId: event.guild_id ?? null, guild, roleId: role.id ?? event.role_id ?? null, name: role.name ?? null, changed, before, after, at: new Date().toISOString() });
            ctx.storage.set("roles", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (!guild?.id) return;
            guilds.set(guild.id, guild.name ?? guild.id);
            for (const role of guild.roles ?? []) roles.set(`${guild.id}:${role.id}`, snapshot(role));
        });
        ctx.gateway.on("GUILD_ROLE_CREATE", event => {
            if (!event.role?.id) return;
            const after = snapshot(event.role);
            roles.set(`${event.guild_id}:${event.role.id}`, after);
            add("created", event, null, after);
        });
        ctx.gateway.on("GUILD_ROLE_UPDATE", event => {
            if (!event.role?.id) return;
            const k = `${event.guild_id}:${event.role.id}`;
            const before = roles.get(k);
            const after = snapshot(event.role);
            roles.set(k, after);
            if (before) add("updated", event, before, after);
        });
        ctx.gateway.on("GUILD_ROLE_DELETE", event => {
            const k = `${event.guild_id}:${event.role_id}`;
            const before = roles.get(k);
            roles.delete(k);
            add("deleted", event, before, null);
        });
    }
});
