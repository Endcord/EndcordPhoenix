export default definePlugin({
    apiVersion: 2,
    name: "Role Hierarchy",
    description: "List observed server roles in position order",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "rolehierarchy",
            description: "List observed server roles in position order",
            options: [{ name: "page", type: "string", description: "Page number" }],
            execute: (args, where) => {
                const guildId = ctx.state.get("channel", where.channelId)?.guild_id;
                if (!guildId) {
                    ctx.ui.toast("Use this command in an observed server channel.");
                    return "";
                }

                let after;
                const roles = [];
                for (let i = 0; i < 8; i++) {
                    const page = ctx.state.list("role", { guildId, after, limit: 128 });
                    roles.push(...page.entries);
                    after = page.next;
                    if (!after) break;
                }
                roles.sort((a, b) => (b.position ?? -1) - (a.position ?? -1));
                const pages = Math.max(1, Math.ceil(roles.length / 8));
                const number = Number(args.page || "1");
                if (!Number.isInteger(number) || number < 1 || number > pages) {
                    ctx.ui.toast(`Choose a page from 1 to ${pages}.`);
                    return "";
                }
                const lines = roles.slice((number - 1) * 8, number * 8).map(role => `${role.position ?? "?"}: ${(role.name || "Unnamed").replace(/\s+/g, " ").slice(0, 48)} (${role.id})`);
                const partial = after || ctx.state.info().truncated.includes("role");
                ctx.ui.toast([`Observed role positions (${number}/${pages}):`, ...lines, !lines.length && "No roles observed.", partial && "Partial role scan."].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
