// Ban Logger: bans and unbans, with the reason when Discord includes one. It reads guild ban events, so it only sees
// servers where you can see the audit trail.

export default definePlugin({
    name: "Ban Logger",
    description: "Keeps a history of members banned and unbanned in your servers, with the reason when one is given.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: [],
    settings: {
        toast: { type: "boolean", default: true, description: "Notify when someone is banned or unbanned" },
        history: { type: "number", default: 200, min: 20, max: 2000, description: "How many ban changes to keep" }
    },
    start(ctx) {
        const guilds = new Map();
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (guild?.id) guilds.set(guild.id, guild.name ?? guild.id);
        });
        const add = (kind, ban) => {
            const guild = guilds.get(ban.guild_id) ?? ban.guild_id ?? "a server";
            const user = ban.user ?? {};
            const name = user.global_name || user.username || user.id || "someone";
            if (ctx.settings.toast) ctx.ui.toast(`${name} was ${kind} ${guild}`);
            const list = ctx.storage.get("bans") ?? [];
            list.push({ kind, guildId: ban.guild_id ?? null, guild, userId: user.id ?? null, username: name, reason: ban.reason ?? null, at: new Date().toISOString() });
            ctx.storage.set("bans", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("GUILD_BAN_ADD", ban => add("banned from", ban));
        ctx.gateway.on("GUILD_BAN_REMOVE", ban => add("unbanned from", ban));
    }
});
