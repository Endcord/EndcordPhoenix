// Link Filter: hides messages that carry links, unless the link is on your allow list. Invite links can be blocked on
// their own, and a blocked message can become a short notice instead of disappearing.

export default definePlugin({
    name: "Link Filter",
    description: "Hides messages with links, with a separate switch for Discord invites and an allow list of sites.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "filters",
    tags: [],
    settings: {
        blockLinks: { type: "boolean", default: true, description: "Hide messages that contain a link" },
        blockInvites: { type: "boolean", default: true, description: "Hide Discord invite links (discord.gg, discord.com/invite)" },
        allow: { type: "string", default: "", description: "Allowed domains, one per line or separated by commas" },
        action: { type: "select", default: "notice", description: "What to do with a matching message", options: [{ label: "Show a notice", value: "notice" }, { label: "Remove it", value: "remove" }] }
    },
    start(ctx) {
        const URL = /https?:\/\/[^\s<>()]+/gi;
        const INVITE = /(?:discord\.gg|discord(?:app)?\.com\/invite)\//i;
        const allowed = host => {
            const list = ctx.settings.allow.split(/[\s,]+/).map(item => item.trim().toLowerCase()).filter(Boolean);
            return list.some(item => host === item || host.endsWith(`.${item}`));
        };
        const test = message => {
            if (typeof message.content !== "string") return false;
            const urls = message.content.match(URL) ?? [];
            if (ctx.settings.blockInvites && INVITE.test(message.content)) return true;
            if (!ctx.settings.blockLinks) return false;
            return urls.some(url => {
                try {
                    return !allowed(new URL(url).hostname.toLowerCase());
                } catch {
                    return true;
                }
            });
        };
        const notice = message => ({ ...message, content: "-# 🔗 hidden by Link Filter", embeds: [], attachments: [] });
        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            if (!test(message)) return;
            return ctx.settings.action === "remove" ? null : notice(message);
        });
        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            if (typeof message.content !== "string" || !test(message)) return;
            if (ctx.settings.action === "notice") return notice(message);
            return ctx.gateway.retype("MESSAGE_DELETE", { id: message.id, channel_id: message.channel_id, guild_id: message.guild_id });
        });
    }
});
