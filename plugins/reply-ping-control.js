// ReplyPingControl: Endcord's ReplyPingControl on Phoenix. A reply to one of your messages pings you or not as you
// choose: never by default, always with the option on, and by user with the lists. It changes whether you are among
// the message's mentions as Discord receives it.

const listed = (list, id) => Boolean(list) && list.split(",").some(entry => entry.trim() === id);

export default definePlugin({
    name: "ReplyPingControl",
    description: "Control whether to always or never get pinged on message replies, with whitelist and blacklist features",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Chat", "Notifications"],
    settings: {
        alwaysPingOnReply: { type: "boolean", default: false, description: "Always get pinged when someone replies to your messages" },
        replyPingWhitelist: { type: "string", default: "", description: "Comma-separated list of User IDs to always receive reply pings from" },
        replyPingBlacklist: { type: "string", default: "", description: "Comma-separated list of User IDs to never receive reply pings from" }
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
