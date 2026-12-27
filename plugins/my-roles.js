export default definePlugin({
    apiVersion: 2,
    name: "My Roles",
    description: "/myroles lists your observed assigned roles in the server where you type it",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Servers", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "myroles",
            description: "List your observed roles; optional page number",
            options: [{ name: "page", description: "Page number", type: "string" }],
            execute: (args, where) => {
                const guild = ctx.state.get("channel", where.channelId)?.guild_id;
                const me = ctx.discord.me()?.id;
                const member = guild && me && ctx.state.get("member", `${guild}:${me}`);
                if (!Array.isArray(member?.roles)) {
                    ctx.ui.toast("Your role assignments haven't been observed in this server.");
                    return "";
                }
                const roles = member.roles.map(id => ctx.state.get("role", `${guild}:${id}`) || { id }).sort((a, b) => (b.position ?? -1) - (a.position ?? -1));
                const pages = Math.max(1, Math.ceil(roles.length / 8));
                const page = Number(args.page || "1");
                if (!Number.isInteger(page) || page < 1 || page > pages) {
                    ctx.ui.toast(`Choose a page from 1 to ${pages}.`);
                    return "";
                }
                const rows = roles.slice((page - 1) * 8, page * 8).map(role => `${(role.name || "Unknown role").replace(/\s+/g, " ").slice(0, 60)} (${role.id})`);
                ctx.ui.toast([`Observed assigned roles (${page}/${pages}):`, ...(rows.length ? rows : ["No roles reported."]), roles.length === 64 && "The observed role list may be capped."].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
