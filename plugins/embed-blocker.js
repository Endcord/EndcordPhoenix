// Embed Blocker: link previews and rich embeds take space and load remote images. This removes them locally, with a switch
// for keeping image and video previews.

export default definePlugin({
    name: "Embed Blocker",
    description: "Removes link previews and rich embeds from messages you see, and can keep image or video previews.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "privacy",
    tags: [],
    settings: {
        keepImages: { type: "boolean", default: false, description: "Keep previews that contain an image" },
        keepVideos: { type: "boolean", default: false, description: "Keep previews that contain a video" },
        notice: { type: "boolean", default: false, description: "Add a small note when an embed was removed" }
    },
    start(ctx) {
        const filter = message => {
            if (!Array.isArray(message.embeds) || !message.embeds.length) return;
            const kept = message.embeds.filter(embed => (ctx.settings.keepImages && embed.image) || (ctx.settings.keepVideos && (embed.video || embed.type === "video")));
            if (kept.length === message.embeds.length) return;
            const content = ctx.settings.notice && kept.length < message.embeds.length ? `${message.content ?? ""}\n-# embed hidden`.trim() : message.content;
            return { ...message, content, embeds: kept };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", filter);
        ctx.gateway.intercept("MESSAGE_UPDATE", filter);
    }
});
