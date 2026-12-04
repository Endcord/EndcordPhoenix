// Pin Tracker: a pinned message is usually important, and the pin timestamp change is the only signal the gateway gives.
// This keeps a short history of pins in channels you can see.

export default definePlugin({
    name: "Pin Tracker",
    description: "Keeps a history of channels whose pinned messages changed, with the time of the change.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "messages",
    tags: [],
    settings: {
        toast: { type: "boolean", default: false, description: "Notify when a pin changes" },
        history: { type: "number", default: 100, min: 10, max: 500, description: "How many pin changes to keep" }
    },
    start(ctx) {
        const channels = new Map();
        const guilds = new Map();
        const nameOf = id => channels.get(id) ?? id;
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (!guild?.id) return;
            guilds.set(guild.id, guild.name ?? guild.id);
            for (const channel of guild.channels ?? []) channels.set(channel.id, channel.name ?? channel.id);
        });
        ctx.gateway.on("CHANNEL_CREATE", channel => {
            if (channel?.id) channels.set(channel.id, channel.name ?? channel.id);
        });
        ctx.gateway.on("CHANNEL_UPDATE", channel => {
            if (channel?.id) channels.set(channel.id, channel.name ?? channels.get(channel.id) ?? channel.id);
        });
        ctx.gateway.on("CHANNEL_PINS_UPDATE", update => {
            const channel = nameOf(update.channel_id);
            const guild = update.guild_id ? guilds.get(update.guild_id) ?? update.guild_id : "direct";
            if (ctx.settings.toast) ctx.ui.toast(`Pins changed in #${channel} (${guild})`);
            const list = ctx.storage.get("pins") ?? [];
            list.push({ channelId: update.channel_id, channel, guildId: update.guild_id ?? null, guild, lastPinTimestamp: update.last_pin_timestamp ?? null, at: new Date().toISOString() });
            ctx.storage.set("pins", list.slice(-ctx.settings.history));
        });
    }
});
