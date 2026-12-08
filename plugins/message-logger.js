// Message Logger: a message someone deletes stays where it was, marked "(deleted)", and an edited message keeps what
// it said before above it, each earlier version marked "(edited)". Discord draws the messages, so the marks are part of
// the text. It knows the messages that arrived while Discord was open; older history loaded later isn't known to it.
//
// Your own edited messages are never changed: Discord would put the marks in the edit box the next time you edit.

/** Messages kept in memory, to know what a deleted message said */
const REMEMBER = 5000;
/** Deleted messages kept in the plugin's storage */
const LOGGED = 200;
/** Earlier versions kept per message */
const VERSIONS = 10;
/** Discord's flag for a message only you can see, which it removes itself */
const EPHEMERAL = 64;

export default definePlugin({
    name: "Message Logger",
    description: "Keeps deleted messages on screen and shows what edited messages said before.",
    authors: [{ name: "Endcord" }],
    version: "2.0.0",
    category: "messages",
    tags: ["popular", "Chat", "Utility"],
    settings: {
        logDeletes: { type: "boolean", default: true, description: "Keep deleted messages" },
        deleteStyle: {
            type: "select",
            default: "label",
            description: "Deleted messages",
            options: [
                { label: "Marked", value: "label" },
                { label: "Crossed out", value: "strike" }
            ]
        },
        logEdits: { type: "boolean", default: true, description: "Show what edited messages said before" },
        ignoreBots: { type: "boolean", default: false, description: "Ignore bots" },
        ignoreSelf: { type: "boolean", default: false, description: "Ignore your own messages" },
        ignoreUsers: { type: "string", default: "", description: "Comma-separated list of user IDs to ignore" },
        ignoreChannels: { type: "string", default: "", description: "Comma-separated list of channel IDs to ignore" },
        ignoreGuilds: { type: "string", default: "", description: "Comma-separated list of guild IDs to ignore" }
    },
    start(ctx) {
        // id -> the message as Discord last sent it, never with our marks in it
        const messages = new Map();
        // id -> what it said before, oldest first
        const versions = new Map();
        // thread id -> the channel it is in, so ignoring a channel ignores its threads too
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
        // The lists are read as Endcord reads them: an id anywhere in the text counts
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
        // Earlier versions over the text, small and grey like Discord's own "(edited)"
        const withVersions = (id, text) => {
            const earlier = (versions.get(id) ?? []).map(oneLine).filter(Boolean).map(old => `-# ${old} (edited)`);
            return [...earlier, text].filter(Boolean).join("\n");
        };
        // Each line struck through; a message with a code block stays as it is, since the marks would break it
        const crossed = text => (text.includes("```") ? text : text.split("\n").map(line => (line.trim() ? `~~${line}~~` : line)).join("\n"));
        const deleted = message => {
            const text = ctx.settings.deleteStyle === "strike" && message.content ? crossed(message.content) : message.content;
            return { ...message, content: [withVersions(message.id, text), "-# (deleted)"].filter(Boolean).join("\n") };
        };
        const log = message => {
            const kept = ctx.storage.get("deleted") ?? [];
            kept.push({
                id: message.id,
                channelId: message.channel_id,
                guildId: message.guild_id ?? null,
                author: { id: message.author.id, username: message.author.username },
                content: message.content,
                versions: versions.get(message.id) ?? [],
                deletedAt: new Date().toISOString()
            });
            ctx.storage.set("deleted", kept.slice(-LOGGED));
        };

        ctx.gateway.on("MESSAGE_CREATE", remember);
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
            if (!ctx.settings.logEdits || ignored(before) || mine(before)) return;
            if (update.content !== undefined && update.content !== before.content) {
                versions.set(update.id, [...(versions.get(update.id) ?? []), before.content].slice(-VERSIONS));
            }
            // An update that carries the text (an edit, or an embed arriving) would put the plain text back
            if (update.content === undefined || !versions.has(update.id)) return;
            return { ...update, content: withVersions(update.id, update.content) };
        });

        ctx.gateway.intercept("MESSAGE_DELETE", deletion => {
            if (!ctx.settings.logDeletes) return;
            const message = messages.get(deletion.id);
            if (!message || ignored(message)) return;
            log(message);
            return ctx.gateway.retype("MESSAGE_UPDATE", deleted(message));
        });

        ctx.gateway.intercept("MESSAGE_DELETE_BULK", bulk => {
            if (!ctx.settings.logDeletes) return;
            const kept = bulk.ids.filter(id => messages.has(id) && !ignored(messages.get(id)));
            if (!kept.length) return;
            kept.forEach(id => log(messages.get(id)));
            const rest = bulk.ids.filter(id => !kept.includes(id));
            // One event goes on per event that came: a lone message is marked like any other; several stay as they were
            if (!rest.length && kept.length === 1) return ctx.gateway.retype("MESSAGE_UPDATE", deleted(messages.get(kept[0])));
            return rest.length ? { ...bulk, ids: rest } : null;
        });
    }
});
