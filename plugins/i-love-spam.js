// Clears Discord's likely-spammer public flag from message authors so their messages aren't hidden

const SPAMMER = 1 << 20;

export default definePlugin({
    apiVersion: 2,
    name: "iLoveSpam",
    description: "Don't hide messages from likely spammers",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "filters",
    tags: ["Utility", "Chat"],
    permissions: ["gateway-write"],
    start(ctx) {
        const unmark = message => {
            const flags = message.author?.public_flags;
            if (!flags || !(flags & SPAMMER)) return;
            return { ...message, author: { ...message.author, public_flags: flags & ~SPAMMER } };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", unmark);
        ctx.gateway.intercept("MESSAGE_UPDATE", unmark);
    }
});
