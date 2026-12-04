// Attachment Hider: keeps image, video or file attachments out of messages you see. A message with only a hidden attachment
// becomes a short notice instead of an empty box.

export default definePlugin({
    name: "Attachment Hider",
    description: "Hides image, video, or file attachments in messages, by kind.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "privacy",
    tags: [],
    settings: {
        images: { type: "boolean", default: false, description: "Hide images" },
        videos: { type: "boolean", default: false, description: "Hide videos" },
        audio: { type: "boolean", default: false, description: "Hide audio files" },
        files: { type: "boolean", default: false, description: "Hide other file attachments" },
        notice: { type: "boolean", default: true, description: "Leave a note where an attachment was hidden" }
    },
    start(ctx) {
        const kind = attachment => {
            const type = String(attachment.content_type ?? "");
            const name = String(attachment.filename ?? "").toLowerCase();
            if (type.startsWith("image/") || /\.(png|jpe?g|gif|webp|avif|bmp|svg)$/.test(name)) return "image";
            if (type.startsWith("video/") || /\.(mp4|webm|mov|mkv|avi)$/.test(name)) return "video";
            if (type.startsWith("audio/") || /\.(mp3|ogg|wav|flac|m4a)$/.test(name)) return "audio";
            return "file";
        };
        const hidden = item => {
            const what = kind(item);
            if (what === "image") return ctx.settings.images;
            if (what === "video") return ctx.settings.videos;
            if (what === "audio") return ctx.settings.audio;
            return ctx.settings.files;
        };
        const filter = message => {
            if (!Array.isArray(message.attachments) || !message.attachments.length) return;
            const kept = message.attachments.filter(item => !hidden(item));
            if (kept.length === message.attachments.length) return;
            const content = ctx.settings.notice && !message.content ? "-# 📎 attachment hidden" : message.content;
            return { ...message, content, attachments: kept };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", filter);
        ctx.gateway.intercept("MESSAGE_UPDATE", filter);
    }
});
