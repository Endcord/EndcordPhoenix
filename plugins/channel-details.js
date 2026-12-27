const kinds = { 0: "Text", 1: "DM", 2: "Voice", 3: "Group DM", 5: "Announcement", 10: "Announcement thread", 11: "Public thread", 12: "Private thread", 13: "Stage", 15: "Forum", 16: "Media" };

export default definePlugin({
    name: "Channel Details",
    description: "Shows the channel and server details from the message menu without a network request.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Chat", "Utility", "new"],
    permissions: ["state"],
    start(ctx) {
        ctx.ui.contextMenu("message", { label: "Channel Details" }, ({ channelId }) => {
            const channel = ctx.state.get("channel", channelId);
            if (!channel) {
                ctx.ui.toast("Channel details haven't been observed yet.");
                return;
            }
            const server = channel.guild_id ? ctx.state.get("guild", channel.guild_id) : null;
            const parent = channel.parent_id ? ctx.state.get("channel", channel.parent_id) : null;
            const lines = [channel.name || kinds[channel.type] || "Channel", kinds[channel.type], server?.name, parent?.name && `Parent: ${parent.name}`, `ID: ${channelId}`];
            ctx.ui.toast(lines.filter(Boolean).join("\n"));
        });
    }
});
