// WebcamStartNotifier: Endcord's WebcamStartNotifier on Phoenix. A chime when someone in your voice channel turns their
// camera on, another when they turn it off, the same sounds Endcord plays.

const START = "https://raw.githubusercontent.com/redbaron2k7/videoStartNotifier/117738bff76699a89531a067e321b6406bffbc88/start.mp3";
const STOP = "https://raw.githubusercontent.com/redbaron2k7/videoStartNotifier/117738bff76699a89531a067e321b6406bffbc88/stop.mp3";

export default definePlugin({
    name: "WebcamStartNotifier",
    description: "Plays a sound when someone enables/disables their camera in a voice channel",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Voice", "Notifications"],
    settings: {
        playInPrivate: { type: "boolean", default: true, description: "Play notification sound in private voice calls (DMs)" },
        playInServer: { type: "boolean", default: true, description: "Play notification sound in server voice channels" }
    },
    start(ctx) {
        // Each user's camera as last seen: from the voice states Discord sends with the servers, then from each change, so
        // the first camera turned on after you join is heard too. Your own changes (muting) leave them alone.
        const video = new Map();
        let myChannel = null;
        let myGuild = null;
        const learn = states => {
            for (const state of Array.isArray(states) ? states : []) {
                if (state?.user_id) video.set(String(state.user_id), Boolean(state.self_video));
            }
        };
        ctx.gateway.on("READY", ready => (ready?.guilds ?? []).forEach(guild => learn(guild?.voice_states)));
        ctx.gateway.on("GUILD_CREATE", guild => learn(guild?.voice_states));
        ctx.gateway.on("VOICE_STATE_UPDATE", state => {
            const me = ctx.discord.me()?.id;
            const user = String(state.user_id);
            if (user === me) {
                myChannel = state.channel_id ? String(state.channel_id) : null;
                myGuild = state.guild_id ? String(state.guild_id) : null;
                return;
            }
            if (!myChannel) return;
            const privateCall = !myGuild;
            if ((privateCall && !ctx.settings.playInPrivate) || (!privateCall && !ctx.settings.playInServer)) return;
            if (String(state.channel_id) !== myChannel) {
                video.delete(user);
                return;
            }
            const before = video.get(user);
            const now = Boolean(state.self_video);
            if (before !== undefined && before !== now) ctx.ui.playSound(now ? START : STOP);
            video.set(user, now);
        });
    }
});
