// ShowMeYourName: Endcord's ShowMeYourName on Phoenix. In servers, the people writing are named by username and nickname
// as you choose ("username nickname", "nickname username" or the username alone), friend nicknames included. It is the
// server nickname of each message as it arrives, so Phoenix's member list shows the same. (DMs keep Phoenix's names:
// a DM has no nickname to carry it.)

export default definePlugin({
    name: "ShowMeYourName",
    description: "Display usernames next to nicks, or no nicks at all",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "appearance",
    tags: ["Appearance", "Customisation"],
    settings: {
        mode: {
            type: "select",
            default: "user-nick",
            description: "How to display usernames and nicks",
            options: [
                { label: "Username then nickname", value: "user-nick" },
                { label: "Nickname then username", value: "nick-user" },
                { label: "Username only", value: "user" }
            ]
        },
        friendNicknames: {
            type: "select",
            default: "dms",
            description: "How to prioritise friend nicknames over server nicknames",
            options: [
                { label: "Show friend nicknames only in direct messages", value: "dms" },
                { label: "Prefer friend nicknames over server nicknames", value: "always" },
                { label: "Prefer server nicknames over friend nicknames", value: "fallback" }
            ]
        },
        displayNames: { type: "boolean", default: false, description: "Use display names in place of usernames" },
        inReplies: { type: "boolean", default: false, description: "Also apply functionality to reply previews" }
    },
    start(ctx) {
        const friendNicknames = new Map();
        const learn = relationship => {
            const id = String(relationship.id ?? relationship.user?.id);
            if (relationship.nickname) friendNicknames.set(id, relationship.nickname);
            else friendNicknames.delete(id);
        };
        ctx.gateway.on("READY", ready => {
            friendNicknames.clear();
            (ready.relationships ?? []).forEach(learn);
        });
        ctx.gateway.on("RELATIONSHIP_ADD", learn);
        ctx.gateway.on("RELATIONSHIP_UPDATE", learn);
        ctx.gateway.on("RELATIONSHIP_REMOVE", relationship => friendNicknames.delete(String(relationship.id)));

        // The name a server message's author goes by, or nothing to leave it
        const named = message => {
            const user = message.author;
            if (!user?.username || !message.member || !message.guild_id) return null;
            const { mode, friendNicknames: friendMode, displayNames } = ctx.settings;
            let username = user.username;
            if (displayNames) username = user.global_name || username;
            let nick = message.member.nick ?? user.global_name ?? user.username;
            const friendNickname = friendNicknames.get(String(user.id));
            if (friendNickname && (friendMode === "always" || (friendMode === "fallback" && !message.member.nick))) nick = friendNickname;
            if (username.toLowerCase() === nick.toLowerCase()) return null;
            const name = mode === "nick-user" ? `${nick} ${username}` : mode === "user" ? username : `${username} ${nick}`;
            return name === message.member.nick ? null : name;
        };
        const rename = message => {
            let changed = null;
            const name = named(message);
            if (name) changed = { ...message, member: { ...message.member, nick: name } };
            const replied = message.referenced_message;
            if (ctx.settings.inReplies && replied) {
                const repliedName = named({ ...replied, guild_id: replied.guild_id ?? message.guild_id });
                if (repliedName) changed = { ...(changed ?? message), referenced_message: { ...replied, member: { ...replied.member, nick: repliedName } } };
            }
            return changed ?? undefined;
        };
        ctx.gateway.intercept("MESSAGE_CREATE", rename);
        ctx.gateway.intercept("MESSAGE_UPDATE", rename);
    }
});
