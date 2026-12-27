// Endcord skips the channel you're looking at. The closest Phoenix gets is the channel you last typed in.

const DM = 1;
const GROUP_DM = 3;

export default definePlugin({
    apiVersion: 2,
    name: "PingNotifications",
    description: "Notifications for mentions, DMs and friends' messages",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Chat", "Friends", "Notifications", "Servers"],
    permissions: ["gateway-read", "ui-actions"],
    settings: {
        friends: { type: "boolean", default: false, description: "Notify when friends send messages in servers" },
        mentions: { type: "boolean", default: true, description: "Notify when someone @mentions you directly" },
        dms: { type: "boolean", default: true, description: "Notify for direct messages (DMs)" },
        showInActive: { type: "boolean", default: false, description: "Notify even for the channel you're in" },
        ignoreMuted: { type: "boolean", default: true, description: "Skip notifications from muted servers, channels, or users" }
    },
    start(ctx) {
        let me = null;
        let status = "online";
        const channels = new Map();
        // user id -> relationship type: 1 friend, 2 blocked
        const relationships = new Map();
        // guild id ("" for DMs) -> { muted, channels: Map(channel id -> muted) }
        const muting = new Map();

        const learnChannel = (channel, guildId) =>
            channels.set(String(channel.id), { name: channel.name, guildId: guildId ? String(guildId) : null, type: channel.type, parent: channel.parent_id ? String(channel.parent_id) : null });
        const learnGuild = guild => {
            for (const channel of [...(guild.channels ?? []), ...(guild.threads ?? [])]) learnChannel(channel, guild.id);
        };
        // A mute as false, or until when: Infinity for good, else the end of a timed mute. Discord sends nothing when a
        // timed mute ends, so it's checked when a message comes.
        const until = entry => {
            if (!entry?.muted) return 0;
            const end = entry.mute_config?.end_time ? Date.parse(entry.mute_config.end_time) : NaN;
            return Number.isFinite(end) ? end : Infinity;
        };
        const learnMuting = entry => {
            const overrides = new Map((entry.channel_overrides ?? []).map(override => [String(override.channel_id), until(override)]));
            muting.set(entry.guild_id ? String(entry.guild_id) : "", { muted: until(entry), channels: overrides });
        };
        const learnRelationship = relationship => relationships.set(String(relationship.id ?? relationship.user?.id), Number(relationship.type));

        ctx.gateway.on("READY", ready => {
            me = ready.user?.id ? String(ready.user.id) : null;
            status = ready.sessions?.[0]?.status ?? status;
            channels.clear();
            relationships.clear();
            muting.clear();
            (ready.guilds ?? []).forEach(learnGuild);
            for (const channel of ready.private_channels ?? []) learnChannel(channel, null);
            (ready.relationships ?? []).forEach(learnRelationship);
            const settings = ready.user_guild_settings;
            (Array.isArray(settings) ? settings : settings?.entries ?? []).forEach(learnMuting);
        });
        ctx.gateway.on("SESSIONS_REPLACE", sessions => {
            const all = Array.isArray(sessions) ? sessions : [];
            status = (all.find(session => session.session_id === "all") ?? all[0])?.status ?? status;
        });
        ctx.gateway.on("GUILD_CREATE", learnGuild);
        ctx.gateway.on("CHANNEL_CREATE", channel => learnChannel(channel, channel.guild_id));
        ctx.gateway.on("THREAD_CREATE", channel => learnChannel(channel, channel.guild_id));
        ctx.gateway.on("RELATIONSHIP_ADD", learnRelationship);
        ctx.gateway.on("RELATIONSHIP_UPDATE", learnRelationship);
        ctx.gateway.on("RELATIONSHIP_REMOVE", relationship => relationships.delete(String(relationship.id)));
        ctx.gateway.on("USER_GUILD_SETTINGS_UPDATE", learnMuting);

        const muted = (channelId, guildId, authorId) => {
            if (!ctx.settings.ignoreMuted) return false;
            if (relationships.get(String(authorId)) === 2) return true;
            const settings = muting.get(guildId ?? "");
            if (!settings) return false;
            const now = Date.now();
            const on = time => (time ?? 0) > now;
            if (on(settings.muted) || on(settings.channels.get(channelId))) return true;
            // A channel in a muted category
            const parent = channels.get(channelId)?.parent;
            return Boolean(parent && on(settings.channels.get(parent)));
        };

        const formatContent = message => {
            let content = message.content || "";
            for (const user of message.mentions ?? []) content = content.replace(new RegExp(`<@!?${user.id}>`, "g"), `@${user.username}`);
            return content.slice(0, 200) + (content.length > 200 ? "..." : "");
        };

        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (!message?.channel_id || !message.author) return;
            const self = me ?? ctx.discord.me()?.id;
            if (String(message.author.id) === String(self)) return;
            const channelId = String(message.channel_id);
            const channel = channels.get(channelId);
            const guildId = message.guild_id ? String(message.guild_id) : channel?.guildId ?? null;
            const isDM = !guildId || channel?.type === DM || channel?.type === GROUP_DM;
            if (muted(channelId, guildId, message.author.id)) return;
            if (!ctx.settings.showInActive && channelId === ctx.discord.currentChannel()) return;
            if (status === "dnd") return;

            const mentioned = (message.mentions ?? []).some(user => String(user.id) === String(self));
            const notify = (ctx.settings.mentions && mentioned)
                || (ctx.settings.friends && relationships.get(String(message.author.id)) === 1 && !isDM)
                || (isDM && ctx.settings.dms);
            if (!notify) return;
            const author = message.author.global_name ?? message.author.username ?? "Unknown";
            const where = channel?.name || (isDM ? "DM" : "Group");
            ctx.ui.toast(`${author} in ${where}: ${formatContent(message)}`);
        });
    },
    stop() {}
});
