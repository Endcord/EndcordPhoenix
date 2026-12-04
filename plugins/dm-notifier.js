// DM Notifier: a notification for direct messages, so a DM is visible even when the Discord window is behind something
// else. Servers are left to Discord's own notifications.

export default definePlugin({
    name: "DM Notifier",
    description: "Brings direct messages to your attention with a notification, even while you are in another app.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "notifications",
    tags: [],
    settings: {
        ignoreBots: { type: "boolean", default: true, description: "Leave direct messages from bots alone" },
        content: { type: "boolean", default: true, description: "Put a short piece of the message in the notification" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many direct messages to remember" }
    },
    start(ctx) {
        const snippet = text => String(text ?? "").replace(/\s+/g, " ").trim().slice(0, 120);
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (!message?.author || message.guild_id) return;
            if (ctx.settings.ignoreBots && message.author.bot) return;
            const me = ctx.discord.me();
            if (me && message.author.id === me.id) return;
            const author = message.author.global_name || message.author.username;
            const detail = ctx.settings.content && message.content ? `: ${snippet(message.content)}` : "";
            ctx.ui.toast(`DM from ${author}${detail}`);
            const list = ctx.storage.get("messages") ?? [];
            list.push({ author: { id: message.author.id, username: author }, channelId: message.channel_id, content: snippet(message.content), at: new Date().toISOString() });
            ctx.storage.set("messages", list.slice(-ctx.settings.history));
        });
    }
});
