export default definePlugin({
    apiVersion: 2,
    name: "Streamer Shield",
    description: "Hides incoming messages while you share your screen, so a DM can't show up on stream",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Utility"],
    permissions: ["gateway-read", "gateway-write", "ui-actions"],
    settings: {
        dms: { type: "boolean", default: true, description: "Hide direct messages while streaming" },
        servers: { type: "boolean", default: false, description: "Hide server messages while streaming" },
        notify: { type: "boolean", default: true, description: "Notify when the shield goes up or down" }
    },
    start(ctx) {
        let streaming = false;
        const apply = streamingNow => {
            if (streaming === streamingNow) return;
            streaming = streamingNow;
            if (ctx.settings.notify) ctx.ui.toast(streaming ? "Streamer Shield is up and hiding messages" : "Streamer Shield is down");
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
