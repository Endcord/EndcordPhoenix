export default definePlugin({
    apiVersion: 2,
    name: "Category Directory",
    description: "List observed server categories with channel counts",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "categories",
            description: "List observed server categories with channel counts",
            options: [{ name: "page", type: "string", description: "Page number" }],
            execute: (args, where) => {
                const guildId = ctx.state.get("channel", where.channelId)?.guild_id;
                if (!guildId) {
                    ctx.ui.toast("Use this command in an observed server channel.");
                    return "";
                }
                let after;
                const rows = [];
                for (let i = 0; i < 8; i++) {
                    const page = ctx.state.list("channel", { guildId, after, limit: 128 });
                    rows.push(...page.entries);
                    after = page.next;
                    if (!after) break;
                }

                const categories = rows.filter(channel => channel.type === 4).sort((a, b) => (a.position ?? 0) - (b.position ?? 0));
                const pages = Math.max(1, Math.ceil(categories.length / 6));
                const number = Number(args.page || "1");
                if (!Number.isInteger(number) || number < 1 || number > pages) {
                    ctx.ui.toast(`Choose a page from 1 to ${pages}.`);
                    return "";
                }
                const label = value => String(value || "Unnamed").replace(/\s+/g, " ").slice(0, 48);
                const lines = categories.slice((number - 1) * 6, number * 6).map(category => {
                    const count = rows.filter(channel => channel.parent_id === category.id).length;
                    return `${label(category.name)}: ${count} observed channels`;
                });
                const partial = after || ctx.state.info().truncated.includes("channel");
                ctx.ui.toast([`Observed categories (${number}/${pages}):`, ...lines, !lines.length && "No categories observed.", partial && "Partial channel scan."].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
