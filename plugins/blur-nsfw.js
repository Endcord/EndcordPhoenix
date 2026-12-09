// BlurNSFW: Endcord's BlurNSFW on Phoenix. Files posted in age-restricted channels arrive marked as spoilers, so Phoenix
// shows them hidden until you click them. (Endcord blurs them with a style until hovered; Phoenix draws messages itself,
// so its own spoiler cover is what hides them, and the blur amount has no counterpart.) Messages loaded from history
// aren't reached.

const IS_SPOILER = 1 << 3;

export default definePlugin({
    name: "BlurNSFW",
    description: "Blur attachments in NSFW channels until hovered",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Appearance"],
    start(ctx) {
        const nsfw = new Set();
        // A thread has no age restriction of its own: it is as age-restricted as the channel it is in
        const learn = channel => {
            if (!channel?.id) return;
            if (channel.nsfw || (channel.parent_id && channel.nsfw === undefined && nsfw.has(String(channel.parent_id)))) nsfw.add(String(channel.id));
            else nsfw.delete(String(channel.id));
        };
        // Channels first, so their threads find them
        const learnGuild = guild => {
            (guild.channels ?? []).forEach(learn);
            (guild.threads ?? []).forEach(learn);
        };
        ctx.gateway.on("READY", ready => (ready.guilds ?? []).forEach(learnGuild));
        ctx.gateway.on("GUILD_CREATE", learnGuild);
        ctx.gateway.on("CHANNEL_CREATE", learn);
        ctx.gateway.on("CHANNEL_UPDATE", learn);
        ctx.gateway.on("THREAD_CREATE", learn);
        ctx.gateway.on("THREAD_LIST_SYNC", sync => (sync?.threads ?? []).forEach(learn));
        const cover = message => {
            if (!nsfw.has(String(message.channel_id)) || !message.attachments?.length) return;
            const attachments = message.attachments.map(attachment => ({
                ...attachment,
                filename: String(attachment.filename ?? "").startsWith("SPOILER_") ? attachment.filename : `SPOILER_${attachment.filename ?? "file"}`,
                flags: (attachment.flags ?? 0) | IS_SPOILER
            }));
            return { ...message, attachments };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", cover);
        ctx.gateway.intercept("MESSAGE_UPDATE", cover);
    }
});
