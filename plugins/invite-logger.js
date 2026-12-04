// Invite Logger: when an invite is created or deleted in a server you can see, this keeps the code, channel and creator.

export default definePlugin({
    name: "Invite Logger",
    description: "Keeps a history of invite links created and deleted in your servers.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: [],
    settings: {
        toast: { type: "boolean", default: false, description: "Notify when an invite is created or deleted" },
        history: { type: "number", default: 200, min: 20, max: 2000, description: "How many invites to keep" }
    },
    start(ctx) {
        const guilds = new Map();
        const channels = new Map();
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (!guild?.id) return;
            guilds.set(guild.id, guild.name ?? guild.id);
            for (const channel of guild.channels ?? []) channels.set(channel.id, channel.name);
        });
        const add = (kind, invite) => {
            const guildId = invite.guild?.id ?? invite.guild_id ?? null;
            const guild = guildId ? guilds.get(guildId) ?? invite.guild?.name ?? guildId : "direct";
            const channelId = invite.channel?.id ?? invite.channel_id ?? null;
            const channel = channelId ? channels.get(channelId) ?? invite.channel?.name ?? channelId : null;
            if (ctx.settings.toast) ctx.ui.toast(`Invite ${invite.code} ${kind}${channel ? ` in #${channel}` : ""}`);
            const list = ctx.storage.get("invites") ?? [];
            list.push({ kind, code: invite.code ?? null, guildId, guild, channelId, channel, inviter: invite.inviter ? (invite.inviter.global_name || invite.inviter.username) : null, uses: invite.uses ?? null, at: new Date().toISOString() });
            ctx.storage.set("invites", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("INVITE_CREATE", invite => add("created", invite));
        ctx.gateway.on("INVITE_DELETE", invite => add("deleted", invite));
    }
});
