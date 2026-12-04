// Channel Filter: hides messages from whole channels or threads. The list can hide channels or keep only the channels on
// it; Discord still marks them read, this only keeps the messages out of sight.

export default definePlugin({
    name: "Channel Filter",
    description: "Hides messages from chosen channels and threads, or shows only chosen ones.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "filters",
    tags: [],
    settings: {
        ids: { type: "string", default: "", description: "Channel ids, one per line or separated by commas" },
        mode: { type: "select", default: "hide", description: "Whether the list hides or allows", options: [{ label: "Hide these channels", value: "hide" }, { label: "Show only these channels", value: "only" }] },
        action: { type: "select", default: "remove", description: "What happens to a matching message", options: [{ label: "Remove it", value: "remove" }, { label: "Fold it into a notice", value: "notice" }] }
    },
    start(ctx) {
        const list = () => ctx.settings.ids.split(/[\s,]+/).map(item => item.trim()).filter(Boolean);
        const test = message => {
            const id = message?.channel_id;
            if (!id) return false;
            const hit = list().includes(id);
            return ctx.settings.mode === "hide" ? hit : !hit;
        };
        const notice = message => ({ ...message, content: "-# 🙈 channel hidden by Channel Filter", embeds: [], attachments: [] });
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
