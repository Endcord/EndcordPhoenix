// Mention Filter: mass pings are rarely for you. This drops messages that ping @everyone or that mention more people than
// the limit, before the ping can draw the client's attention.

export default definePlugin({
    name: "Mention Filter",
    description: "Hides messages that ping @everyone or mention more people than you allow.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "filters",
    tags: [],
    settings: {
        everyone: { type: "boolean", default: true, description: "Hide @everyone and @here pings" },
        maxMentions: { type: "number", default: 5, min: 1, max: 100, description: "Hide messages that mention more people than this" },
        keepReplies: { type: "boolean", default: true, description: "Never hide a message that replies to you" }
    },
    start(ctx) {
        const isReplyToMe = message => {
            const me = ctx.discord.me();
            return Boolean(me && Array.isArray(message.mentions) && message.mentions.some(user => user.id === me.id));
        };
        const test = message => {
            if (ctx.settings.keepReplies && isReplyToMe(message)) return false;
            if (ctx.settings.everyone && message.mention_everyone) return true;
            return Array.isArray(message.mentions) && message.mentions.length > ctx.settings.maxMentions;
        };
        ctx.gateway.intercept("MESSAGE_CREATE", message => (test(message) ? null : undefined));
        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            if (!test(message)) return;
            return ctx.gateway.retype("MESSAGE_DELETE", { id: message.id, channel_id: message.channel_id, guild_id: message.guild_id });
        });
    }
});
