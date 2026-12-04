// Voice Logger: joins, leaves, moves and screen shares in voice channels. The self_stream flag is also what Streamer Shield
// watches, but this is the readable history.

export default definePlugin({
    name: "Voice Logger",
    description: "Keeps a history of voice channel joins, leaves, moves, and screen shares.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["popular"],
    settings: {
        joins: { type: "boolean", default: true, description: "Record joins" },
        leaves: { type: "boolean", default: true, description: "Record leaves" },
        moves: { type: "boolean", default: true, description: "Record moves between channels" },
        stream: { type: "boolean", default: true, description: "Record when someone starts or stops sharing" },
        ignoreSelf: { type: "boolean", default: false, description: "Leave your own voice state alone" },
        toast: { type: "boolean", default: false, description: "Notify for these changes" },
        history: { type: "number", default: 300, min: 20, max: 2000, description: "How many changes to keep" }
    },
    start(ctx) {
        let me = null;
        const guilds = new Map();
        const channels = new Map();
        const places = new Map();
        const nameOf = state => {
            const user = state.member?.user ?? state.user ?? {};
            return user.global_name || user.username || state.user_id || "someone";
        };
        const where = id => id ? channels.get(id) ?? id : null;
        const add = (kind, state, detail) => {
            const guild = guilds.get(state.guild_id) ?? state.guild_id ?? "direct";
            const list = ctx.storage.get("voice") ?? [];
            list.push({ kind, guildId: state.guild_id ?? null, guild, channelId: state.channel_id ?? null, channel: where(state.channel_id), userId: state.user_id ?? null, username: nameOf(state), detail: detail ?? null, at: new Date().toISOString() });
            ctx.storage.set("voice", list.slice(-ctx.settings.history));
            if (ctx.settings.toast) ctx.ui.toast(`${nameOf(state)} ${detail ?? kind}`);
        };
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (!guild?.id) return;
            guilds.set(guild.id, guild.name ?? guild.id);
            for (const channel of guild.channels ?? []) if ([2, 13].includes(channel.type)) channels.set(channel.id, channel.name);
        });
        ctx.gateway.on("CHANNEL_CREATE", channel => {
            if ([2, 13].includes(channel.type)) channels.set(channel.id, channel.name);
        });
        ctx.gateway.on("CHANNEL_UPDATE", channel => {
            if ([2, 13].includes(channel.type)) channels.set(channel.id, channel.name);
        });
        ctx.gateway.on("VOICE_STATE_UPDATE", state => {
            me ??= ctx.discord.me();
            if (ctx.settings.ignoreSelf && me && state.user_id === me.id) return;
            const key = `${state.guild_id ?? "dm"}:${state.user_id}`;
            const before = places.get(key) ?? { channel: null, stream: false };
            const next = { channel: state.channel_id ?? null, stream: Boolean(state.self_stream) };
            places.set(key, next);
            if (before.channel !== next.channel) {
                if (!before.channel && next.channel && ctx.settings.joins) add("joined", state, `joined ${where(next.channel)}`);
                else if (before.channel && !next.channel && ctx.settings.leaves) add("left", state, `left ${where(before.channel)}`);
                else if (before.channel && next.channel && ctx.settings.moves) add("moved", state, `moved from ${where(before.channel)} to ${where(next.channel)}`);
            }
            if (before.stream !== next.stream && ctx.settings.stream) {
                add(next.stream ? "started sharing" : "stopped sharing", state, next.stream ? "started sharing their screen" : "stopped sharing their screen");
            }
        });
    }
});
