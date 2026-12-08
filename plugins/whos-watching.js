// WhosWatching: Endcord's WhosWatching on Phoenix. Who watches your stream: Discord tells the streamer the viewers'
// ids (STREAM_CREATE and STREAM_UPDATE), and a Windows notification says who started or stopped watching. "Copy who's
// watching" puts the current list on the clipboard. (Endcord shows them when you hover the screen-share icon, which
// Phoenix draws itself.)

export default definePlugin({
    name: "WhosWatching",
    description: "See who is watching your stream",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "social",
    tags: ["Activity"],
    settings: {
        notify: { type: "boolean", default: true, description: "Notify when someone starts or stops watching" }
    },
    actions: {
        copy: { label: "Copy", description: "Copy who's watching your stream" }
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

        ctx.gateway.on("GUILD_MEMBER_LIST_UPDATE", update => {
            for (const op of update.ops ?? []) for (const item of [...(op.items ?? []), ...(op.item ? [op.item] : [])]) person(item.member?.user);
        });
        ctx.gateway.on("VOICE_STATE_UPDATE", state => person(state.member?.user));
        // stream key -> viewer ids, for your own streams
        const streams = new Map();
        const mine = key => {
            const me = ctx.discord.me()?.id;
            return Boolean(me) && typeof key === "string" && key.split(":").pop() === me;
        };
        const update = stream => {
            if (!mine(stream.stream_key)) return;
            const before = streams.get(stream.stream_key) ?? [];
            const now = (stream.viewer_ids ?? []).map(String);
            streams.set(stream.stream_key, now);
            if (!ctx.settings.notify) return;
            const joined = now.filter(id => !before.includes(id));
            const left = before.filter(id => !now.includes(id));
            if (joined.length) ctx.ui.toast(`${joined.map(nameOf).join(", ")} started watching your stream (${now.length} watching)`);
            if (left.length) ctx.ui.toast(`${left.map(nameOf).join(", ")} stopped watching your stream (${now.length} watching)`);
        };
        ctx.gateway.on("STREAM_CREATE", update);
        ctx.gateway.on("STREAM_UPDATE", update);
        ctx.gateway.on("STREAM_DELETE", stream => streams.delete(stream.stream_key));
        ctx.ui.onAction("copy", () => {
            const viewers = [...new Set([...streams.values()].flat())];
            ctx.ui.copy(viewers.length ? `Watching your stream: ${viewers.map(nameOf).join(", ")}` : "Nobody is watching your stream.");
            ctx.ui.toast(viewers.length ? `${viewers.length} watching: copied` : "Nobody is watching your stream.");
        });
    }
});
