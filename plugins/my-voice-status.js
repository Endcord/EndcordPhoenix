export default definePlugin({
    apiVersion: 2,
    name: "My Voice Status",
    description: "Show your observed voice state in this server",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "myvoicestatus",
            description: "Show your observed voice state in this server",
            options: [],
            execute: (args, where) => {
                const guildId = ctx.state.get("channel", where.channelId)?.guild_id;
                if (!guildId) {
                    ctx.ui.toast("Use this command in an observed server channel.");
                    return "";
                }

                const me = ctx.discord.me()?.id;
                const voice = me && ctx.state.get("voice", `${guildId}:${me}`);
                if (!voice) {
                    ctx.ui.toast("Your active voice state has not been observed in this server.");
                    return "";
                }
                const channel = ctx.state.get("channel", voice.channel_id);
                const fields = [["Mute", "mute"], ["Deaf", "deaf"], ["Self mute", "self_mute"], ["Self deaf", "self_deaf"], ["Camera", "self_video"], ["Stream", "self_stream"], ["Suppressed", "suppress"]];
                const lines = fields.map(([label, key]) => `${label}: ${voice[key] === true ? "yes" : voice[key] === false ? "no" : "unknown"}`);
                ctx.ui.toast([`Observed voice state: ${(channel?.name || voice.channel_id).replace(/\s+/g, " ").slice(0, 48)}`, ...lines].join("\n"));
                return "";
            }
        });
    }
});
