// Adds you to or removes you from a reply's mentions as Discord receives it.

const listed = (list, id) => Boolean(list) && list.split(",").some(entry => entry.trim() === id);

export default definePlugin({
    apiVersion: 2,
    name: "ReplyPingControl",
    description: "Choose whether replies to your messages ping you, with per-user exceptions",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Chat", "Notifications"],
    permissions: ["gateway-write"],
    settings: {
        alwaysPingOnReply: { type: "boolean", default: false, description: "Always get pinged when someone replies to your messages" },
        replyPingWhitelist: { type: "string", default: "", description: "Comma-separated user IDs whose replies always ping you" },
        replyPingBlacklist: { type: "string", default: "", description: "Comma-separated user IDs whose replies never ping you" }
    },
    start(ctx) {
        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            const me = ctx.discord.me();
            const author = message.author?.id;
            if (!me || !author || author === me.id) return;
            const replied = message.referenced_message;
            if (!replied || replied.author?.id !== me.id) return;
            const { replyPingBlacklist, replyPingWhitelist, alwaysPingOnReply } = ctx.settings;
            const mentions = message.mentions ?? [];
            const without = mentions.filter(mention => mention.id !== me.id);
            if (listed(replyPingBlacklist, author)) return without.length === mentions.length ? undefined : { ...message, mentions: without };
            if (alwaysPingOnReply || listed(replyPingWhitelist, author)) {
                if (mentions.some(mention => mention.id === me.id)) return;
                return { ...message, mentions: [...mentions, me] };
            }
            if (without.length !== mentions.length) return { ...message, mentions: without };
        });
    }
});
