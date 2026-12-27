// Endcord writes these into the friend's DM as a message only you see. Phoenix has no such message, so they're
// Desktop notifications, and the setting about silent DM messages has nothing to do.

const ids = text => text.split(/[\s,]+/).filter(Boolean);

function listed(names) {
    if (names.length < 2) return names.join("");
    return `${names.slice(0, -1).join(", ")} and ${names[names.length - 1]}`;
}

export default definePlugin({
    apiVersion: 2,
    name: "VoiceJoinMessages",
    description: "Notifies you when a friend joins a voice channel, with who else is there",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Servers", "Utility", "Voice"],
    permissions: ["gateway-read", "ui-actions"],
    settings: {
        friendDirectMessages: { type: "boolean", default: true, description: "Notify when a friend joins a voice channel" },
        friendDirectMessagesShowMembers: { type: "boolean", default: true, description: "Name the others already in the channel" },
        friendDirectMessagesShowMemberCount: { type: "boolean", default: false, description: "Say how many others are in the channel" },
        friendDirectMessagesSelf: { type: "boolean", default: false, description: "Also notify when you're in that channel" },
        allowedFriends: { type: "string", default: "", description: "Only these friends (IDs, comma or space separated). Empty is every friend" },
        ignoredFriends: { type: "string", default: "", description: "Never these friends (IDs, comma or space separated)" },
        ignoreBlockedUsers: { type: "boolean", default: true, description: "Ignore blocked users" }
    },
    start(ctx) {
        let me = null;
        // user id -> voice channel id, for everyone Discord tells us about
        const voice = new Map();
        const channels = new Map();
        const names = new Map();
        const relationships = new Map();
        const person = user => {
            if (user?.id) names.set(String(user.id), user.global_name || user.username || String(user.id));
        };
        // A channel @everyone can't see is left out, so a friend in a private call isn't announced. VIEW_CHANNEL is 1 << 10.
        const hidden = (channel, guildId) =>
            (channel.permission_overwrites ?? []).some(overwrite => String(overwrite.id) === String(guildId) && (BigInt(overwrite.deny ?? 0) & 1024n) !== 0n);
        const learnChannel = (channel, guildId) => {
            if (channel.type !== 2 && channel.type !== 13) return;
            if (hidden(channel, guildId)) channels.delete(String(channel.id));
            else channels.set(String(channel.id), channel.name);
        };
        const learnGuild = guild => {
            for (const channel of guild.channels ?? []) learnChannel(channel, guild.id);
            for (const member of guild.members ?? []) person(member.user);
            for (const state of guild.voice_states ?? []) if (state.channel_id) voice.set(String(state.user_id), String(state.channel_id));
        };
        const learnRelationship = relationship => {
            relationships.set(String(relationship.id ?? relationship.user?.id), Number(relationship.type));
            person(relationship.user);
        };

        ctx.gateway.on("READY", ready => {
            me = ready.user?.id ? String(ready.user.id) : null;
            voice.clear();
            [ready.user, ...(ready.users ?? [])].forEach(person);
            (ready.guilds ?? []).forEach(learnGuild);
            (ready.relationships ?? []).forEach(learnRelationship);
        });
        ctx.gateway.on("GUILD_CREATE", learnGuild);
        // Discord may send who is in voice a moment after READY
        ctx.gateway.on("READY_SUPPLEMENTAL", supplement => (supplement.guilds ?? []).forEach(learnGuild));
        ctx.gateway.on("CHANNEL_CREATE", channel => channel.guild_id && learnChannel(channel, channel.guild_id));
        ctx.gateway.on("CHANNEL_UPDATE", channel => channel.guild_id && learnChannel(channel, channel.guild_id));
        ctx.gateway.on("CHANNEL_DELETE", channel => channels.delete(String(channel.id)));
        ctx.gateway.on("RELATIONSHIP_ADD", learnRelationship);
        ctx.gateway.on("RELATIONSHIP_UPDATE", learnRelationship);
        ctx.gateway.on("RELATIONSHIP_REMOVE", relationship => relationships.delete(String(relationship.id)));

        const allowed = id => {
            if (relationships.get(id) !== 1) return false;
            if (ids(ctx.settings.ignoredFriends).includes(id)) return false;
            const only = ids(ctx.settings.allowedFriends);
            return only.length === 0 || only.includes(id);
        };

        ctx.gateway.on("VOICE_STATE_UPDATE", state => {
            const id = String(state.user_id);
            person(state.member?.user);
            const before = voice.get(id) ?? null;
            const now = state.channel_id ? String(state.channel_id) : null;
            if (now) voice.set(id, now);
            else voice.delete(id);
            const s = ctx.settings;
            if (!s.friendDirectMessages || before === now || before !== null || now === null || id === me) return;
            if (s.ignoreBlockedUsers && relationships.get(id) === 2) return;
            if (!allowed(id) || !channels.has(now)) return;
            if (me && voice.get(me) === now && !s.friendDirectMessagesSelf) return;

            const others = [...voice].filter(([user, channel]) => channel === now && user !== id).map(([user]) => names.get(user) ?? user);
            let rest = "";
            if (s.friendDirectMessagesShowMembers || s.friendDirectMessagesShowMemberCount) {
                if (others.length === 0) rest = ", nobody else is there";
                else if (s.friendDirectMessagesShowMemberCount) rest = ` with ${others.length} other${others.length === 1 ? "" : "s"}`;
                if (s.friendDirectMessagesShowMembers && others.length > 0) rest += `${s.friendDirectMessagesShowMemberCount ? ": " : " with "}${listed(others)}`;
            }
            ctx.ui.toast(`${names.get(id) ?? id} joined #${channels.get(now)}${rest}`);
        });
    },
    stop() {}
});
