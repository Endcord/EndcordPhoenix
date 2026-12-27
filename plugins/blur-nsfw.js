// Files in age-restricted channels arrive marked as spoilers. Endcord blurs them with CSS, but Phoenix draws messages
// itself, so its spoiler cover does the hiding. Messages loaded from history aren't reached.

const IS_SPOILER = 1 << 3;

export default definePlugin({
    apiVersion: 2,
    name: "BlurNSFW",
    description: "Hide attachments in NSFW channels behind a spoiler until clicked",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Appearance"],
    permissions: ["gateway-read", "gateway-write"],
    start(ctx) {
        const nsfw = new Set();
        // Threads take their parent channel's age restriction
        const learn = channel => {
            if (!channel?.id) return;
            if (channel.nsfw || (channel.parent_id && channel.nsfw === undefined && nsfw.has(String(channel.parent_id)))) nsfw.add(String(channel.id));
            else nsfw.delete(String(channel.id));
        };
        // Channels before threads, so each thread finds its parent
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
