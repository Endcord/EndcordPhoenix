// MessageNotifier: Endcord's MessageNotifier on Phoenix. A Windows notification when one of the people you list sends a
// message, saying where, except in the channel you last typed in (Endcord's "the channel you're looking at").

export default definePlugin({
    name: "MessageNotifier",
    description: "Get toasts for when chosen users send a message",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Chat", "Notifications"],
    settings: {
        users: { type: "string", default: "", description: "Comma separated list of user ids to get message toasts for" }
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

        ctx.gateway.on("MESSAGE_CREATE", message => {
            person(message.author);
            if ((message.type ?? 0) !== 0 || ctx.discord.currentChannel() === String(message.channel_id)) return;
            const ids = ctx.settings.users.split(",").map(id => id.trim()).filter(Boolean);
            if (!ids.includes(message.author?.id)) return;
            const username = message.author.global_name ?? message.author.username;
            ctx.ui.toast(`${username} sent a message in ${placeOf(message.channel_id)}`);
        });
    }
});
