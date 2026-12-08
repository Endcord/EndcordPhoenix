// NoDMWhileStreaming: Endcord's NoDMWhileStreaming on Phoenix. While you share your screen or a window, DMs and group
// DMs arrive silent (Discord's "suppress notifications" flag), so no notification shows them on stream. When you stop,
// a notification says how many came in. (Endcord also hides them in the DM list; Phoenix draws that list itself.)

const SUPPRESS_NOTIFICATIONS = 1 << 12;

export default definePlugin({
    name: "NoDMWhileStreaming",
    description: "Hides DM and Group DM notifications while you are streaming",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Notifications"],
    settings: {
        summary: { type: "boolean", default: true, description: "Tell how many DMs came in once you stop streaming" }
    },
    start(ctx) {
        let streaming = false;
        let held = 0;
        ctx.gateway.on("VOICE_STATE_UPDATE", state => {
            if (String(state.user_id) !== ctx.discord.me()?.id) return;
            const now = Boolean(state.self_stream) && Boolean(state.channel_id);
            if (streaming && !now && held && ctx.settings.summary) ctx.ui.toast(`${held} DM${held === 1 ? "" : "s"} came in while you streamed.`);
            if (!now) held = 0;
            streaming = now;
        });
        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            if (!streaming || message.guild_id || message.author?.id === ctx.discord.me()?.id) return;
            held++;
            return { ...message, flags: (message.flags ?? 0) | SUPPRESS_NOTIFICATIONS };
        });
    }
});
