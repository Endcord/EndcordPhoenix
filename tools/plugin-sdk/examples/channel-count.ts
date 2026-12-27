import { definePlugin, type StatePage } from "@endcord/api";

export default definePlugin({
    apiVersion: 2,
    name: "Channel Count",
    description: "Shows how many channels Endcord has observed in the current server.",
    authors: [{ name: "Endcord" }],
    permissions: ["state", "ui-actions"],
    settings: {
        includeThreads: { type: "boolean", default: false, description: "Include threads", page: "count" }
    },
    ui: { pages: [{ id: "count", title: "Channel count", nodes: [
        { type: "heading", text: "Observed channels" },
        { type: "notice", text: "Counts channels seen this session, not Discord's full cache." },
        { type: "card", title: "Count options", nodes: [{ type: "setting", key: "includeThreads" }] }
    ] }] },
    start(ctx) {
        ctx.commands.register({
            name: "channelcount",
            description: "Count observed channels without sending a message",
            options: [{ name: "guild", type: "string", description: "Server ID, if different from the current server" }],
            execute({ guild }, { channelId, guildId }) {
                const target = guild ?? guildId ?? ctx.state.get("channel", channelId)?.guild_id;
                if (!target || !ctx.state.get("guild", target)) {
                    ctx.ui.toast("No observed server found");
                    return "";
                }
                let count = 0;
                let after: string | null = null;
                for (let i = 0; i < 8; i++) {
                    const page: StatePage<"channel"> = ctx.state.list("channel", { guildId: target, after });
                    count += page.entries.filter(channel => ctx.settings.includeThreads || ![10, 11, 12].includes(channel.type ?? -1)).length;
                    after = page.next;
                    if (after === null) break;
                }
                ctx.ui.toast(`${after === null ? "" : "At least "}${count} observed channels`);
                return "";
            }
        });
    }
});
