export default definePlugin({
    apiVersion: 2,
    name: "Stage Overview",
    description: "Summarize observed speakers and listeners in stage channels",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "stageoverview",
            description: "Summarize observed speakers and listeners in stage channels",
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

                const stages = new Map(rows.filter(channel => channel.type === 13).map(channel => [channel.id, { channel, speakers: 0, listeners: 0, unknown: 0 }]));
                let voiceAfter;
                for (let i = 0; i < 8; i++) {
                    const page = ctx.state.list("voice", { guildId, after: voiceAfter, limit: 128 });
                    for (const voice of page.entries) {
                        const stage = stages.get(voice.channel_id);
                        if (!stage) continue;
                        if (voice.suppress === false) stage.speakers++;
                        else if (voice.suppress === true) stage.listeners++;
                        else stage.unknown++;
                    }
                    voiceAfter = page.next;
                    if (!voiceAfter) break;
                }
                const lines = [...stages.values()].slice(0, 8).map(({ channel, speakers, listeners, unknown }) => `${(channel.name || channel.id).replace(/\s+/g, " ").slice(0, 48)}: ${speakers} speakers, ${listeners} listeners, ${unknown} unknown`);
                const partial = after || voiceAfter || ctx.state.info().truncated.some(kind => kind === "voice" || kind === "channel");
                ctx.ui.toast(["Observed stage states:", ...lines, !lines.length && "No stage channels observed.", stages.size > lines.length && `${stages.size - lines.length} more stages observed.`, partial && "Partial scan."].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
