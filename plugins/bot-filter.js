// Bot Filter: keeps bot output out of the way while leaving the bots you actually use. It drops messages from bots by
// default and always lets the allow list through.

export default definePlugin({
    name: "Bot Filter",
    description: "Hides messages from bots, with an allow list for the ones you want to keep.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "filters",
    tags: [],
    settings: {
        hideAll: { type: "boolean", default: true, description: "Hide messages from every bot" },
        allow: { type: "string", default: "", description: "Bot user ids to keep, one per line or separated by commas" },
        action: { type: "select", default: "remove", description: "What happens to a bot message", options: [{ label: "Remove it", value: "remove" }, { label: "Fold it into a notice", value: "notice" }] }
    },
    start(ctx) {
        const allowed = id => ctx.settings.allow.split(/[\s,]+/).map(item => item.trim()).filter(Boolean).includes(id);
        const test = message => ctx.settings.hideAll && message?.author?.bot && !allowed(message.author.id);
        const notice = message => ({ ...message, content: "-# 🤖 bot message hidden", embeds: [], attachments: [] });
        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            if (!test(message)) return;
            return ctx.settings.action === "notice" ? notice(message) : null;
        });
        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            if (!test(message)) return;
            return ctx.settings.action === "notice" ? notice(message) : ctx.gateway.retype("MESSAGE_DELETE", { id: message.id, channel_id: message.channel_id, guild_id: message.guild_id });
        });
    }
});
