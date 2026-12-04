// Member Counter: keeps the member count each server started with and adjusts it as members join and leave, so the panel
// has a live number without asking Discord for it again.

export default definePlugin({
    name: "Member Counter",
    description: "Tracks live member counts for your servers and notes every hundredth member.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: [],
    settings: {
        milestone: { type: "number", default: 100, min: 0, max: 100000, description: "Notify when a server crosses this many members (0 turns milestones off)" },
        toast: { type: "boolean", default: false, description: "Notify at each milestone" }
    },
    start(ctx) {
        const counts = () => ctx.storage.get("guilds") ?? {};
        const update = (guildId, change) => {
            if (!guildId) return;
            const guilds = counts();
            const entry = guilds[guildId] ?? { name: guildId, count: 0 };
            const before = entry.count;
            entry.count = Math.max(0, before + change);
            guilds[guildId] = entry;
            ctx.storage.set("guilds", guilds);
            const step = ctx.settings.milestone;
            if (ctx.settings.toast && step > 0 && Math.floor(before / step) < Math.floor(entry.count / step)) {
                ctx.ui.toast(`${entry.name} reached ${Math.floor(entry.count / step) * step} members`);
            }
        };
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (!guild?.id) return;
            const guilds = counts();
            guilds[guild.id] = { name: guild.name ?? guild.id, count: Number(guild.member_count ?? guild.members?.length ?? 0), icon: guild.icon ?? null };
            ctx.storage.set("guilds", guilds);
        });
        ctx.gateway.on("GUILD_UPDATE", guild => {
            if (!guild?.id) return;
            const guilds = counts();
            if (!guilds[guild.id]) guilds[guild.id] = { name: guild.name ?? guild.id, count: 0 };
            if (guild.name) guilds[guild.id].name = guild.name;
            if (guild.icon !== undefined) guilds[guild.id].icon = guild.icon;
            if (typeof guild.member_count === "number") guilds[guild.id].count = guild.member_count;
            ctx.storage.set("guilds", guilds);
        });
        ctx.gateway.on("GUILD_MEMBER_ADD", member => update(member.guild_id, 1));
        ctx.gateway.on("GUILD_MEMBER_REMOVE", member => update(member.guild_id, -1));
    }
});
