// Sounds an alarm when someone you list types in the channel you last typed in or joins your voice channel. Endcord
// ships its own list of accounts. This one only knows the people you list.

const ALARM = "https://www.myinstants.com/media/sounds/nextel-walkie-talkie.mp3";

export default definePlugin({
    apiVersion: 2,
    name: "AntiSnitch",
    description: "Sounds an alarm when chosen people type in your channel or join your call",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    warning: "Downloads the alarm from MyInstants when it first plays.",
    tags: ["Privacy", "Utility"],
    permissions: ["gateway-read", "net", "ui-actions"],
    settings: {
        users: { type: "string", default: "", description: "User IDs to alert about, separated by commas" },
        volume: { type: "number", default: 100, min: 0, max: 100, description: "Alarm volume" },
        typingAlerts: { type: "boolean", default: true, description: "Alert when one of them types in your channel" }
    },
    start(ctx) {
        // Names of people, channels and servers, as Discord sends them this session
        const names = new Map();
        const channels = new Map();
        const guilds = new Map();
        const person = user => {
            if (user?.id && (user.global_name || user.username)) names.set(String(user.id), user.global_name || user.username);
        };
        const learnGuild = guild => {
            guilds.set(String(guild.id), guild.properties?.name ?? guild.name ?? "a server");
            for (const channel of [...(guild.channels ?? []), ...(guild.threads ?? [])]) channels.set(String(channel.id), { name: channel.name, guildId: String(guild.id), type: channel.type });
            for (const member of guild.members ?? []) person(member.user);
        };
        ctx.gateway.on("READY", ready => {
            [ready.user, ...(ready.users ?? [])].forEach(person);
            (ready.guilds ?? []).forEach(learnGuild);
            for (const channel of ready.private_channels ?? []) channels.set(String(channel.id), { name: channel.name, guildId: null, type: channel.type });
            for (const relationship of ready.relationships ?? []) person(relationship.user);
        });
        ctx.gateway.on("GUILD_CREATE", learnGuild);
        ctx.gateway.on("CHANNEL_CREATE", channel => channels.set(String(channel.id), { name: channel.name, guildId: channel.guild_id ? String(channel.guild_id) : null, type: channel.type }));
        ctx.gateway.on("THREAD_CREATE", channel => channels.set(String(channel.id), { name: channel.name, guildId: String(channel.guild_id), type: channel.type }));
        const nameOf = id => names.get(String(id)) ?? String(id);
        const placeOf = channelId => {
            const channel = channels.get(String(channelId));
            if (!channel) return "a chat";
            if (channel.guildId) return `${guilds.get(channel.guildId) ?? "a server"}#${channel.name ?? "channel"}`;
            return channel.name || "their dms";
        };

        const snitch = id => ctx.settings.users.split(",").map(entry => entry.trim()).includes(String(id));
        const alarm = text => {
            ctx.ui.toast(text);
            ctx.ui.playSound(ALARM, ctx.settings.volume);
        };
        ctx.gateway.on("TYPING_START", typing => {
            person(typing.member?.user);
            if (!ctx.settings.typingAlerts || !snitch(typing.user_id)) return;
            const current = ctx.discord.currentChannel();
            if (current && current !== String(typing.channel_id)) return;
            alarm(`SNITCH ALERT: User ${typing.user_id} (${nameOf(typing.user_id)}) is typing`);
        });
        // user id -> voice channel id, yours included
        const voice = new Map();
        ctx.gateway.on("VOICE_STATE_UPDATE", state => {
            person(state.member?.user);
            const user = String(state.user_id);
            const before = voice.get(user);
            voice.set(user, state.channel_id ? String(state.channel_id) : null);
            const me = ctx.discord.me()?.id;
            if (!state.channel_id || user === me || before === String(state.channel_id)) return;
            if (voice.get(me) !== String(state.channel_id) || !snitch(user)) return;
            alarm(`SNITCH ALERT: User ${user} (${nameOf(user)}) detected`);
        });
        const learnVoice = guild => {
            for (const state of guild.voice_states ?? []) voice.set(String(state.user_id), state.channel_id ? String(state.channel_id) : null);
        };
        ctx.gateway.on("GUILD_CREATE", learnVoice);
        // Discord may send who is in voice a moment after READY
        ctx.gateway.on("READY_SUPPLEMENTAL", supplement => (supplement.guilds ?? []).forEach(learnVoice));
    }
});
