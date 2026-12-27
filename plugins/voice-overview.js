export default definePlugin({
    apiVersion: 2,
    name: "Voice Overview",
    description: "/voiceroster summarizes observed voice occupancy in the server where you type it",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Voice", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "voiceroster",
            description: "Show observed voice occupancy; optional voice channel ID",
            options: [{ name: "channel", description: "Voice channel ID", type: "string" }],
            execute: (args, where) => {
                const guildId = ctx.state.get("channel", where.channelId)?.guild_id;
                if (!guildId) {
                    ctx.ui.toast("Voice overview needs an observed server channel.");
                    return "";
                }
                const target = args.channel && ctx.state.get("channel", args.channel);
                if (args.channel && (!target || target.guild_id !== guildId || ![2, 13].includes(target.type))) {
                    ctx.ui.toast("That voice channel hasn't been observed in this server.");
                    return "";
                }
                const counts = new Map();
                let after;
                for (let n = 0; n < 4; n++) {
                    const page = ctx.state.list("voice", { guildId, after, limit: 64 });
                    for (const voice of page.entries) {
                        if (target && voice.channel_id !== target.id) continue;
                        counts.set(voice.channel_id, (counts.get(voice.channel_id) || 0) + 1);
                    }
                    after = page.next || undefined;
                    if (!after) break;
                }
                if (target && !counts.has(target.id)) counts.set(target.id, 0);
                const rows = [...counts].sort((a, b) => b[1] - a[1]);
                const lines = rows.slice(0, 8).map(([id, count]) => {
                    const channel = ctx.state.get("channel", id);
                    const name = (channel?.name || id).replace(/\s+/g, " ").slice(0, 60);
                    return `${name}: ${count} observed`;
                });
                if (rows.length > 8) lines.push(`${rows.length - 8} more observed voice channels.`);
                if (after || ctx.state.info().truncated.includes("voice")) lines.push("Partial scan; observed counts only.");
                ctx.ui.toast(["Voice occupancy (observed only):", ...(lines.length ? lines : ["No active voice states observed."])].join("\n"));
                return "";
            }
        });
    }
});
