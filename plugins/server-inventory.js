export default definePlugin({
    apiVersion: 2,
    name: "Server Inventory",
    description: "Count observed channels by type in this server",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "serverinventory",
            description: "Count observed channels by type in this server",
            options: [],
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

                const types = { 0: "Text", 2: "Voice", 4: "Category", 5: "Announcement", 10: "Announcement thread", 11: "Public thread", 12: "Private thread", 13: "Stage", 15: "Forum", 16: "Media" };
                const counts = new Map();
                for (const row of rows) {
                    const type = types[row.type] || "Other";
                    counts.set(type, (counts.get(type) || 0) + 1);
                }
                const partial = after || ctx.state.info().truncated.includes("channel");
                ctx.ui.toast(["Server inventory (observed only):", ...[...counts].sort().map(([type, count]) => `${type}: ${count}`), `Total: ${rows.length}`, partial && "Partial channel scan."].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
