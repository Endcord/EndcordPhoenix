// The marks are written into the message text, since Phoenix draws messages itself. Only messages that arrived while
// Discord was open are known. Phoenix removes your own deleted messages before the event comes, so those are sent back
// as new messages, and your own edit history goes in a card so it stays out of the edit box.

const REMEMBER = 5000;
const LOGGED = 200;
const VERSIONS = 10;
// messages only you can see, which Discord removes by itself
const EPHEMERAL = 64;

export default definePlugin({
    name: "Message Logger",
    description: "Keeps deleted messages on screen and shows what edited messages said before",
    authors: [{ name: "Endcord" }],
    version: "2.0.0",
    category: "messages",
    tags: ["popular", "Chat", "Utility"],
    permissions: ["gateway"],
    settings: {
        logDeletes: { type: "boolean", default: true, description: "Keep deleted messages" },
        deleteStyle: {
            type: "select",
            default: "text",
            description: "How deleted messages look",
            options: [
                { label: "Red text", value: "text" },
                { label: "Marked", value: "label" },
                { label: "Crossed out", value: "strike" }
            ]
        },
        logEdits: { type: "boolean", default: true, description: "Show what edited messages said before" },
        ignoreBots: { type: "boolean", default: false, description: "Ignore bots" },
        ignoreSelf: { type: "boolean", default: false, description: "Ignore your own messages" },
        ignoreUsers: { type: "string", default: "", description: "Comma-separated list of user IDs to ignore" },
        ignoreChannels: { type: "string", default: "", description: "Comma-separated list of channel IDs to ignore" },
        ignoreGuilds: { type: "string", default: "", description: "Comma-separated list of server IDs to ignore" }
    },
    start(ctx) {
        // id -> message as Discord last sent it, without our marks
        const messages = new Map();
        // id -> earlier texts, oldest first
        const versions = new Map();
        // thread id -> parent channel, so ignoring a channel covers its threads
        const parents = new Map();
        let me = null;

        const remember = message => {
            messages.delete(message.id);
            messages.set(message.id, message);
            while (messages.size > REMEMBER) {
                const oldest = messages.keys().next().value;
                messages.delete(oldest);
                versions.delete(oldest);
            }
        };
        const mine = message => {
            me ??= ctx.discord.me();
            return Boolean(me && message?.author?.id === me.id);
        };
        // an id anywhere in the list text counts, as in Endcord
        const listed = (list, id) => Boolean(id) && list.includes(id);
        const ignored = message => {
            if (!message?.author) return true;
            if ((message.flags ?? 0) & EPHEMERAL) return true;
            if (ctx.settings.ignoreBots && message.author.bot) return true;
            if (ctx.settings.ignoreSelf && mine(message)) return true;
            const { ignoreUsers, ignoreChannels, ignoreGuilds } = ctx.settings;
            return listed(ignoreUsers, message.author.id)
                || listed(ignoreChannels, message.channel_id)
                || listed(ignoreChannels, parents.get(message.channel_id))
                || listed(ignoreGuilds, message.guild_id);
        };

        const oneLine = text => (text ?? "").split("\n").map(line => line.trim()).filter(Boolean).join(" ").slice(0, 400);
        // earlier versions above the text, as small subtext
        const withVersions = (id, text) => {
            const earlier = (versions.get(id) ?? []).map(oneLine).filter(Boolean).map(old => `-# ${old} (edited)`);
            return [...earlier, text].filter(Boolean).join("\n");
        };
        // a message with a code block is left alone, the marks would break it
        const crossed = text => (text.includes("```") ? text : text.split("\n").map(line => (line.trim() ? `~~${line}~~` : line)).join("\n"));
        // "Red text" is an ansi code block. A fence inside would end the block, so it gets zero-width spaces.
        const RED = "\u001b[0;31m";
        const red = text => {
            const lines = text.replace(/```/g, "`\u200b`\u200b`").replace(/\u001b/g, "").split("\n");
            return ["```ansi", ...lines.map(line => `${RED}${line}`), "```"].join("\n");
        };
        const styled = text => {
            if (!text) return text;
            if (ctx.settings.deleteStyle === "strike") return crossed(text);
            if (ctx.settings.deleteStyle === "label") return text;
            return red(text);
        };
        const deleted = message => ({ ...message, content: [withVersions(message.id, styled(message.content)), "-# (deleted)"].filter(Boolean).join("\n") });
        // your own history goes in a card, since Discord puts your message's text in the edit box
        const historyCard = id => ({
            type: "rich",
            color: 0x80848e,
            description: (versions.get(id) ?? []).map(oneLine).filter(Boolean).map(old => `${old} (edited)`).join("\n").slice(0, 4000),
            footer: { text: "Message Logger" }
        });
        const withHistoryCard = (id, embeds) => [...(embeds ?? []).filter(embed => embed?.footer?.text !== "Message Logger"), historyCard(id)];
        // one storage write per event, however many messages it deleted
        const log = gone => {
            const kept = ctx.storage.get("deleted") ?? [];
            for (const message of gone) {
                kept.push({
                    id: message.id,
                    channelId: message.channel_id,
                    guildId: message.guild_id ?? null,
                    author: { id: message.author.id, username: message.author.username },
                    content: message.content,
                    versions: versions.get(message.id) ?? [],
                    deletedAt: new Date().toISOString()
                });
            }
            ctx.storage.set("deleted", kept.slice(-LOGGED));
        };
        // Phoenix already removed your own, so it comes back as a new message, without the nonce that would tie it to a
        // pending send
        const comeBack = message => {
            if (mine(message)) {
                const { nonce: _nonce, ...kept } = deleted(message);
                return ctx.gateway.retype("MESSAGE_CREATE", { ...kept, embeds: (message.embeds ?? []).filter(embed => embed?.footer?.text !== "Message Logger") });
            }
            return ctx.gateway.retype("MESSAGE_UPDATE", deleted(message));
        };

        // Cached in an intercept, the same stage edits are compared at, so later plugins' changes don't look like edits
        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            remember(message);
        });
        const thread = channel => {
            if (channel?.id && channel.parent_id) parents.set(channel.id, channel.parent_id);
        };
        ctx.gateway.on("GUILD_CREATE", guild => (guild.threads ?? []).forEach(thread));
        ctx.gateway.on("THREAD_CREATE", thread);
        ctx.gateway.on("THREAD_UPDATE", thread);
        ctx.gateway.on("THREAD_LIST_SYNC", sync => (sync.threads ?? []).forEach(thread));

        ctx.gateway.intercept("MESSAGE_UPDATE", update => {
            const before = messages.get(update.id);
            if (!before) {
                if (update.author) remember(update);
                return;
            }
            remember({ ...before, ...update });
            if (!ctx.settings.logEdits || ignored(before)) return;
            if (update.content !== undefined && update.content !== before.content) {
                versions.set(update.id, [...(versions.get(update.id) ?? []), before.content].slice(-VERSIONS));
            }
            if (!versions.has(update.id)) return;
            if (mine(before)) {
                // an update without embeds keeps the old ones, so the card goes with those
                return { ...update, embeds: withHistoryCard(update.id, update.embeds ?? before.embeds) };
            }
            // an update with content (an edit, or an embed arriving) would put the plain text back
            if (update.content === undefined) return;
            return { ...update, content: withVersions(update.id, update.content) };
        });

        ctx.gateway.intercept("MESSAGE_DELETE", deletion => {
            if (!ctx.settings.logDeletes) return;
            const message = messages.get(deletion.id);
            if (!message || ignored(message)) return;
            log([message]);
            return comeBack(message);
        });

        ctx.gateway.intercept("MESSAGE_DELETE_BULK", bulk => {
            if (!ctx.settings.logDeletes) return;
            const kept = (Array.isArray(bulk.ids) ? bulk.ids : []).filter(id => messages.has(id) && !ignored(messages.get(id)));
            if (!kept.length) return;
            log(kept.map(id => messages.get(id)));
            const rest = bulk.ids.filter(id => !kept.includes(id));
            // One event in gives one event out, so only a lone message can be marked. Several are just kept.
            if (!rest.length && kept.length === 1) return comeBack(messages.get(kept[0]));
            return rest.length ? { ...bulk, ids: rest } : null;
        });
    }
});
