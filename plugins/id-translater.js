// ID Translater: Endcord's ID Translater on Phoenix. Bare Discord ids in messages you receive become mentions of the
// user, channel or role they are (as far as Discord has told this session), or with the option on, links to the
// message. Messages that already mention someone are left as they are.

export default definePlugin({
    name: "ID Translater",
    description: "Automatically translates Discord IDs to clickable @ mentions or # references",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    settings: {
        translateUserIds: { type: "boolean", default: true, description: "Convert user IDs to clickable @ mentions" },
        translateChannelIds: { type: "boolean", default: true, description: "Convert channel IDs to clickable # references" },
        translateRoleIds: { type: "boolean", default: true, description: "Convert role IDs to clickable @& mentions" },
        translateMessageIds: { type: "boolean", default: false, description: "Convert message IDs to clickable links" },
        translateOwnMessages: { type: "boolean", default: false, description: "Translate IDs in your own sent messages" },
        minIdLength: { type: "number", default: 17, min: 1, max: 30, description: "Minimum ID length to convert (Discord: 17-19 digits)" },
        maxIdLength: { type: "number", default: 19, min: 1, max: 30, description: "Maximum ID length to convert" }
    },
    start(ctx) {
        const users = new Set();
        const channels = new Map();
        const roles = new Map();
        const user = person => {
            if (person?.id) users.add(String(person.id));
        };
        const learnGuild = guild => {
            const id = String(guild.id);
            for (const channel of [...(guild.channels ?? []), ...(guild.threads ?? [])]) channels.set(String(channel.id), id);
            roles.set(id, new Set((guild.roles ?? []).map(role => String(role.id))));
            for (const member of guild.members ?? []) user(member.user);
        };
        ctx.gateway.on("READY", ready => {
            user(ready.user);
            (ready.users ?? []).forEach(user);
            (ready.guilds ?? []).forEach(learnGuild);
            for (const channel of ready.private_channels ?? []) channels.set(String(channel.id), null);
        });
        ctx.gateway.on("GUILD_CREATE", learnGuild);
        ctx.gateway.on("GUILD_ROLE_CREATE", event => roles.get(String(event.guild_id))?.add(String(event.role.id)));
        ctx.gateway.on("CHANNEL_CREATE", channel => channels.set(String(channel.id), channel.guild_id ? String(channel.guild_id) : null));
        ctx.gateway.on("THREAD_CREATE", channel => channels.set(String(channel.id), String(channel.guild_id)));
        ctx.gateway.on("GUILD_MEMBER_ADD", member => user(member.user));
        ctx.gateway.on("GUILD_MEMBERS_CHUNK", chunk => (chunk.members ?? []).forEach(member => user(member.user)));
        ctx.gateway.on("PRESENCE_UPDATE", presence => user(presence.user));
        ctx.gateway.on("RELATIONSHIP_ADD", relationship => user(relationship.user));

        // Already inside a mention or a link?
        const inContext = (content, id, index) => {
            const before = content.substring(Math.max(0, index - 5), index);
            const after = content.substring(index + id.length, Math.min(content.length, index + id.length + 5));
            if (before.includes("<@") || before.includes("<#") || before.includes("<@&")) return true;
            if (before.match(/[:/.]/) || after.match(/[:/.]/)) return true;
            return before.endsWith("@") || before.endsWith("#") || after.startsWith("@") || after.startsWith("#");
        };
        const translate = (content, channelId) => {
            const s = ctx.settings;
            if (!s.translateUserIds && !s.translateChannelIds && !s.translateRoleIds && !s.translateMessageIds) return content;
            // Each setting is checked on its own, so the two may come the wrong way round
            const shortest = Math.max(1, Math.floor(Math.min(s.minIdLength, s.maxIdLength)));
            const longest = Math.max(shortest, Math.floor(Math.max(s.minIdLength, s.maxIdLength)));
            const regex = new RegExp(`\\b\\d{${shortest},${longest}}\\b`, "g");
            const replacements = new Map();
            const found = [];
            let match;
            while ((match = regex.exec(content)) !== null) {
                const [id] = match;
                if (inContext(content, id, match.index) || replacements.has(id)) continue;
                let replacement = null;
                const guildId = channels.get(channelId);
                if (s.translateUserIds && users.has(id)) replacement = `<@${id}>`;
                else if (s.translateChannelIds && channels.has(id)) replacement = `<#${id}>`;
                else if (s.translateRoleIds && guildId && roles.get(guildId)?.has(id)) replacement = `<@&${id}>`;
                else if (s.translateMessageIds && channelId) replacement = `https://discord.com/channels/${guildId ?? "@me"}/${channelId}/${id}`;
                if (replacement) {
                    replacements.set(id, replacement);
                    found.push({ id, index: match.index });
                }
            }
            let out = content;
            for (const { id, index } of found.reverse()) out = out.substring(0, index) + replacements.get(id) + out.substring(index + id.length);
            return out;
        };
        const received = message => {
            if (!message.content) return;
            user(message.author);
            (message.mentions ?? []).forEach(user);
            const me = ctx.discord.me()?.id;
            if (me && message.author?.id === me && !ctx.settings.translateOwnMessages) return;
            if (message.content.includes("<@") || message.content.includes("<#")) return;
            const content = translate(message.content, String(message.channel_id));
            if (content !== message.content) return { ...message, content };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", received);
        ctx.gateway.intercept("MESSAGE_UPDATE", received);
    }
});
