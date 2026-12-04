// User Filter: hides messages from particular accounts. The list can be a block list or the only people you want to see,
// and it works on both new messages and edits.

export default definePlugin({
    name: "User Filter",
    description: "Hides messages from chosen accounts, or shows only chosen accounts.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "filters",
    tags: [],
    settings: {
        ids: { type: "string", default: "", description: "User ids, one per line or separated by commas" },
        mode: { type: "select", default: "hide", description: "Whether the list hides or allows", options: [{ label: "Hide messages from these people", value: "hide" }, { label: "Show only these people", value: "only" }] },
        action: { type: "select", default: "remove", description: "What happens to a matching message", options: [{ label: "Remove it", value: "remove" }, { label: "Fold it into a notice", value: "notice" }] }
    },
    start(ctx) {
        const list = () => ctx.settings.ids.split(/[\s,]+/).map(item => item.trim()).filter(Boolean);
        const test = message => {
            const id = message?.author?.id;
            if (!id) return false;
            const hit = list().includes(id);
            return ctx.settings.mode === "hide" ? hit : !hit;
        };
        const notice = message => ({ ...message, content: "-# 🙈 message hidden by User Filter", embeds: [], attachments: [] });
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
