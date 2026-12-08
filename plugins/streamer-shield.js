// Streamer Shield: while you are sharing your screen, a direct message popping up is the classic stream leak. This drops
// incoming DMs (and optionally server messages) for as long as your own voice state says you are streaming.

export default definePlugin({
    name: "Streamer Shield",
    description: "Hides incoming messages while you are screen sharing, so a private DM cannot appear on stream.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Utility"],
    settings: {
        dms: { type: "boolean", default: true, description: "Hide direct messages while streaming" },
        servers: { type: "boolean", default: false, description: "Hide server messages while streaming" },
        notify: { type: "boolean", default: true, description: "Note when the shield goes up or down" }
    },
    start(ctx) {
        let streaming = false;
        const apply = streamingNow => {
            if (streaming === streamingNow) return;
            streaming = streamingNow;
            if (ctx.settings.notify) ctx.ui.toast(streaming ? "Streamer Shield is up: messages are hidden" : "Streamer Shield is down");
            ctx.log.info(`streamer shield ${streaming ? "up" : "down"}`);
        };
        ctx.gateway.on("VOICE_STATE_UPDATE", state => {
            const me = ctx.discord.me();
            if (!me || state.user_id !== me.id) return;
            apply(Boolean(state.self_stream));
        });
        ctx.gateway.on("READY", () => apply(false));
        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            if (!streaming) return;
            if (message.guild_id ? !ctx.settings.servers : !ctx.settings.dms) return;
            return null;
        });
    }
});
