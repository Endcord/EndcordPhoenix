// The voice state you send says muted while the microphone keeps sending. The state that comes back is set to the real
// one so Discord doesn't mute itself. Discord only sends your state on a join, mute or deafen, so the switch waits for one.

export default definePlugin({
    name: "FakeMute",
    description: "Appear muted to others in voice while your microphone stays on. Switch it on in the settings.",
    warning: "Discord can suspend accounts for this: it tells Discord's servers you're muted when you aren't.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["popular", "Voice", "Utility"],
    permissions: ["gateway"],
    settings: {
        active: { type: "boolean", default: false, description: "Appear muted without muting" }
    },
    start(ctx) {
        // The mute Discord really sent last
        let realMute = null;

        ctx.gateway.onSend("VOICE_STATE_UPDATE", state => {
            realMute = Boolean(state.self_mute);
            if (ctx.settings.active && !state.self_mute) return { ...state, self_mute: true };
        });

        ctx.gateway.intercept("VOICE_STATE_UPDATE", voice => {
            const me = ctx.discord.me()?.id;
            if (!ctx.settings.active || !me || voice.user_id !== me || realMute !== false || !voice.self_mute) return;
            return { ...voice, self_mute: false };
        });

        ctx.onSettingsChange(key => {
            if (key !== "active") return;
            ctx.ui.toast(
                ctx.settings.active
                    ? "Fake Mute is on. Mute and unmute once, or join a channel, for others to see it."
                    : "Fake Mute is off. Mute and unmute once, or join a channel, for the change to reach others."
            );
        });
    }
});
