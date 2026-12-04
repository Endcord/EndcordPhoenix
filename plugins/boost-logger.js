// Boost Logger: a server boost shows up as a premium_since value on a member, and a boost count on the guild. This turns
// those fields into a readable "boosted" / "boost ended" history.

export default definePlugin({
    name: "Boost Logger",
    description: "Notifies you when someone boosts a server or a boost ends, with the server's boost level.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: [],
    settings: {
        toast: { type: "boolean", default: true, description: "Notify when a boost starts or ends" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many boost changes to keep" }
    },
    start(ctx) {
        const guilds = new Map();
        const boosted = new Map();
        const key = (guildId, userId) => `${guildId}:${userId}`;
        const add = (kind, guildId, user) => {
            const name = user?.global_name || user?.username || user?.id || "someone";
            const guild = guilds.get(guildId) ?? { name: guildId, tier: 0, count: null };
            if (ctx.settings.toast) ctx.ui.toast(kind === "boost" ? `${name} boosted ${guild.name}` : `A boost ended on ${guild.name}`);
            const list = ctx.storage.get("boosts") ?? [];
            list.push({ kind, guildId, guild: guild.name, userId: user?.id ?? null, username: name, tier: guild.tier, count: guild.count, at: new Date().toISOString() });
            ctx.storage.set("boosts", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (!guild?.id) return;
            guilds.set(guild.id, { name: guild.name ?? guild.id, tier: Number(guild.premium_tier ?? 0), count: guild.premium_subscription_count ?? null });
            for (const member of guild.members ?? []) {
                if (member.user?.id) boosted.set(key(guild.id, member.user.id), member.premium_since ?? null);
            }
        });
        ctx.gateway.on("GUILD_UPDATE", guild => {
            if (!guild?.id) return;
            const before = guilds.get(guild.id) ?? { name: guild.id, tier: 0, count: null };
            const next = { ...before, name: guild.name ?? before.name, tier: guild.premium_tier === undefined ? before.tier : Number(guild.premium_tier), count: guild.premium_subscription_count ?? before.count };
            guilds.set(guild.id, next);
            if (typeof before.count === "number" && typeof next.count === "number" && next.count !== before.count) {
                const list = ctx.storage.get("boosts") ?? [];
                list.push({ kind: next.count > before.count ? "count up" : "count down", guildId: guild.id, guild: next.name, userId: null, username: null, tier: next.tier, count: next.count, at: new Date().toISOString() });
                ctx.storage.set("boosts", list.slice(-ctx.settings.history));
            }
        });
        ctx.gateway.on("GUILD_MEMBER_UPDATE", member => {
            if (!member?.guild_id || !member.user?.id) return;
            const id = key(member.guild_id, member.user.id);
            const before = boosted.get(id);
            const next = member.premium_since ?? null;
            boosted.set(id, next);
            if (before === undefined || before === next) return;
            if (!before && next) add("boost", member.guild_id, member.user);
            else if (before && !next) add("unboost", member.guild_id, member.user);
        });
    }
});
