// BypassStatus: Endcord's BypassStatus on Phoenix. While you are on Do Not Disturb, messages from the people, servers
// and channels you list still notify you: a Windows notification with who wrote it and where, its text with mentions
// spelled out. (Endcord adds them from right-click menus; here they are the lists below.)

export default definePlugin({
    name: "BypassStatus",
    description: "Still get notifications from specific sources when in do not disturb mode.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Notifications", "Utility"],
    settings: {
        guilds: { type: "string", default: "", description: "Guilds to let bypass (notified when pinged anywhere in guild)" },
        channels: { type: "string", default: "", description: "Channels to let bypass (notified when pinged in that channel)" },
        users: { type: "string", default: "", description: "Users to let bypass (notified for all messages sent in DMs)" },
        allowOutsideOfDms: { type: "boolean", default: false, description: "Allow selected users to bypass status outside of DMs too (acts like a channel/guild bypass, but it's for all messages sent by the selected users)" }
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

        let status = "online";
        ctx.gateway.on("READY", ready => {
            status = ready.sessions?.[0]?.status ?? status;
        });
        ctx.gateway.on("SESSIONS_REPLACE", sessions => {
            const all = Array.isArray(sessions) ? sessions : [];
            status = (all.find(session => session.session_id === "all") ?? all[0])?.status ?? status;
        });
        const list = key => ctx.settings[key].replace(/\s/g, "").split(",").filter(Boolean);
        ctx.gateway.on("MESSAGE_CREATE", message => {
            person(message.author);
            (message.mentions ?? []).forEach(person);
            const me = ctx.discord.me()?.id;
            if (status !== "dnd" || !message.author || message.author.id === me) return;
            const channel = channels.get(String(message.channel_id));
            const guildId = message.guild_id ? String(message.guild_id) : channel?.guildId ?? null;
            const pinged = (message.mentions ?? []).some(mention => mention.id === me) || message.mention_everyone;
            const byUser = list("users").includes(message.author.id) && (!guildId || ctx.settings.allowOutsideOfDms);
            const byGuild = guildId && pinged && list("guilds").includes(guildId);
            const byChannel = pinged && list("channels").includes(String(message.channel_id));
            if (!byUser && !byGuild && !byChannel) return;
            const text = String(message.content ?? "")
                .replace(/<#(\d+)>/g, (_, id) => `#${channels.get(id)?.name ?? id}`)
                .replace(/<@!?(\d+)>/g, (_, id) => `@${nameOf(id)}`);
            const who = message.author.global_name ?? message.author.username;
            ctx.ui.toast(`${who}${guildId ? ` (${placeOf(message.channel_id)})` : ""}: ${text}`);
        });
    }
});
