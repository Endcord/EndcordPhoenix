export default definePlugin({
    apiVersion: 2,
    name: "Presence Breakdown",
    description: "Count observed presence statuses in this server",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "presencebreakdown",
            description: "Count observed presence statuses in this server",
            options: [],
            execute: (args, where) => {
                const guildId = ctx.state.get("channel", where.channelId)?.guild_id;
                if (!guildId) {
                    ctx.ui.toast("Use this command in an observed server channel.");
                    return "";
                }

                let after;
                const counts = { online: 0, idle: 0, dnd: 0, offline: 0, invisible: 0 };
                for (let i = 0; i < 8; i++) {
                    const page = ctx.state.list("presence", { guildId, after, limit: 128 });
                    for (const presence of page.entries) {
                        if (Object.hasOwn(counts, presence.status)) counts[presence.status]++;
                    }
                    after = page.next;
                    if (!after) break;
                }
                const partial = after || ctx.state.info().truncated.includes("presence");
                ctx.ui.toast(["Observed presences (not member totals):", ...Object.entries(counts).map(([status, count]) => `${status}: ${count}`), partial && "Partial scan."].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
