// FakeMute: Endcord's FakeMute on Phoenix. While it is on, the voice state Discord sends says you are muted, so the
// others see you muted, but your microphone keeps sending: Discord itself isn't muted. The voice state coming back
// for you is turned back to what Discord really has, so it doesn't mute itself from it.
//
// Discord sends your voice state when you join a channel or change your mute or deafen; the switch takes effect then
// (mute and unmute once to send it right away). Endcord's buttons by your name and in the chat bar have no place in
// Phoenix's own panels: the switch is in this plugin's settings.

export default definePlugin({
    name: "FakeMute",
    description: "Appear muted to others in voice channels while keeping your microphone active. Toggle from the plugin's settings.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["popular", "Voice", "Utility"],
    settings: {
        active: { type: "boolean", default: false, description: "Fake Mute: appear muted without muting" }
    },
    start(ctx) {
        // What Discord last really sent for your mute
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
                    ? "Fake Mute is on: mute and unmute once, or join a channel, and the others see you muted."
                    : "Fake Mute is off: mute and unmute once, or join a channel, and the others see you as you are."
            );
        });
    }
});
