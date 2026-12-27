export default definePlugin({
    apiVersion: 2,
    name: "Slowmode Directory",
    description: "List observed channels with configured slowmode",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "slowmodes",
            description: "List observed channels with configured slowmode",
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

                const channels = rows.filter(channel => channel.rate_limit_per_user > 0).sort((a, b) => b.rate_limit_per_user - a.rate_limit_per_user);
                const lines = channels.slice(0, 8).map(channel => `${(channel.name || channel.id).replace(/\s+/g, " ").slice(0, 48)}: ${channel.rate_limit_per_user}s`);
                const partial = after || ctx.state.info().truncated.includes("channel");
                ctx.ui.toast(["Observed channel slowmodes:", ...lines, !lines.length && "No nonzero slowmodes observed.", channels.length > lines.length && `${channels.length - lines.length} more channels observed.`, partial && "Partial channel scan."].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
