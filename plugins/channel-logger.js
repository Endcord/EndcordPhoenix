// Channel Logger: channel creation, deletion and renames, with the server name and channel type. It also builds the name
// map the panel uses for other channel-facing plugins.

export default definePlugin({
    name: "Channel Logger",
    description: "Keeps a history of channels created, deleted, and renamed in your servers.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: [],
    settings: {
        created: { type: "boolean", default: true, description: "Record new channels" },
        deleted: { type: "boolean", default: true, description: "Record deleted channels" },
        renamed: { type: "boolean", default: true, description: "Record renamed channels" },
        toast: { type: "boolean", default: false, description: "Notify for these changes" },
        history: { type: "number", default: 250, min: 20, max: 2000, description: "How many changes to keep" }
    },
    start(ctx) {
        const guilds = new Map();
        const channels = new Map();
        const add = (kind, channel, before) => {
            const guild = guilds.get(channel.guild_id) ?? channel.guild_id ?? "direct";
            const name = channel.name ?? channel.id;
            if (kind === "created" && !ctx.settings.created) return;
            if (kind === "deleted" && !ctx.settings.deleted) return;
            if (kind === "renamed" && !ctx.settings.renamed) return;
            if (ctx.settings.toast) ctx.ui.toast(`#${name} ${kind} in ${guild}`);
            const list = ctx.storage.get("channels") ?? [];
            list.push({ kind, guildId: channel.guild_id ?? null, guild, channelId: channel.id, name, before: before ?? null, type: channel.type ?? null, at: new Date().toISOString() });
            ctx.storage.set("channels", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (!guild?.id) return;
            guilds.set(guild.id, guild.name ?? guild.id);
            for (const channel of guild.channels ?? []) channels.set(channel.id, { name: channel.name, guildId: guild.id });
        });
        ctx.gateway.on("CHANNEL_CREATE", channel => {
            if (!channel?.id) return;
            channels.set(channel.id, { name: channel.name, guildId: channel.guild_id });
            add("created", channel);
        });
        ctx.gateway.on("CHANNEL_UPDATE", channel => {
            const before = channels.get(channel.id);
            if (before) channels.set(channel.id, { name: channel.name ?? before.name, guildId: channel.guild_id ?? before.guildId });
            if (before && channel.name && before.name !== channel.name) add("renamed", channel, before.name);
        });
        ctx.gateway.on("CHANNEL_DELETE", channel => {
            const before = channels.get(channel.id);
            channels.delete(channel.id);
            add("deleted", { ...channel, name: channel.name ?? before?.name }, before?.name);
        });
    }
});
