// iLoveSpam: Endcord's iLoveSpam on Phoenix. Messages from people Discord marks as likely spammers aren't hidden: the
// mark (public flag 1 << 20) is taken off the authors of the messages Discord receives.

const SPAMMER = 1 << 20;

export default definePlugin({
    name: "iLoveSpam",
    description: "Do not hide messages from 'likely spammers'",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "filters",
    tags: ["Utility", "Chat"],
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
