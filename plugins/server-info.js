const verification = ["None", "Low", "Medium", "High", "Very high"];

export default definePlugin({
    apiVersion: 2,
    name: "ServerInfo",
    description: "Shows observed server details from the message menu without requesting data",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Servers", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.ui.contextMenu("message", { label: "Server Info" }, ({ channelId }) => {
            const channel = ctx.state.get("channel", channelId);
            if (!channel) {
                ctx.ui.toast("Channel details haven't been observed yet.");
                return;
            }
            if (!channel.guild_id) {
                ctx.ui.toast("This channel has no observed server.");
                return;
            }
            const guild = ctx.state.get("guild", channel.guild_id);
            if (!guild || guild.unavailable) {
                ctx.ui.toast("Server details haven't been observed yet.");
                return;
            }
            const owner = guild.owner_id && ctx.state.get("user", guild.owner_id);
            const name = owner?.global_name || owner?.username;
            const lines = [guild.name || "Server", `ID: ${guild.id}`];
            if (guild.owner_id) lines.push(`Owner: ${name ? `${name} (${guild.owner_id})` : guild.owner_id}`);
            if (Number.isInteger(guild.member_count)) lines.push(`Reported members: ${guild.member_count}`);
            if (Number.isInteger(guild.premium_tier)) lines.push(`Boost level: ${guild.premium_tier}`);
            if (verification[guild.verification_level]) lines.push(`Verification: ${verification[guild.verification_level]}`);
            if (Number.isInteger(guild.afk_timeout)) lines.push(`AFK timeout: ${guild.afk_timeout}s`);
            ctx.ui.toast(lines.join("\n"));
        });
    }
});
