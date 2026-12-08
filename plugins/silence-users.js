// SilenceUsers: Endcord's SilenceUsers on Phoenix. Messages from the people you list don't ping you or count on a
// server's badge: their mentions are taken out as Discord receives them. Their messages and DMs are untouched.

export default definePlugin({
    name: "SilenceUsers",
    description: "Silences @mention pings and server badge counts from specific users. Regular messages and DMs are untouched.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Notifications"],
    settings: {
        mutedUserIds: { type: "string", default: "", description: "Comma-separated Discord user IDs to silence pings and server badges." }
    },
    start(ctx) {
        const muted = () => new Set(ctx.settings.mutedUserIds.split(",").map(id => id.trim()).filter(Boolean));
        const silence = message => {
            const ids = muted();
            const author = String(message.author?.id ?? "");
            if (!ids.size || !author || !ids.has(author)) return;
            if (!message.mention_everyone && !message.mention_roles?.length && !message.mentions?.length) return;
            return { ...message, mention_everyone: false, mention_roles: [], mentions: [] };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", silence);
        ctx.gateway.intercept("MESSAGE_UPDATE", silence);
    }
});
