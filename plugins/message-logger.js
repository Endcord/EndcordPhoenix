// Message Logger: a message someone deletes stays where it was, in red (Endcord's "Red text": Phoenix colours an ansi
// code block) and marked "(deleted)", and an edited message keeps what it said before above it, each earlier version
// marked "(edited)". Everyone's messages, your own included. Discord draws the messages, so the marks are part of the
// message. It knows the messages that arrived while Discord was open; older history loaded later isn't known to it.
//
// Your own messages: Phoenix takes a message you delete off the screen itself, before Discord says it was deleted, so
// yours come back as a message again rather than as a change to one. What your own edited messages said before goes
// in a small card under them instead of in their text, which Discord would put in the edit box the next time you edit.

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
            default: "text",
            description: "The style of deleted messages",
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
        // Red: the text in an ansi code block, every line in red. A fence inside it would end the block, so it is broken up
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
        // Your own edited message's earlier versions, in a small card under it: the text stays yours to edit
        const historyCard = id => ({
            type: "rich",
            color: 0x80848e,
            description: (versions.get(id) ?? []).map(oneLine).filter(Boolean).map(old => `${old} (edited)`).join("\n").slice(0, 4000),
            footer: { text: "Message Logger" }
        });
        const withHistoryCard = (id, embeds) => [...(embeds ?? []).filter(embed => embed?.footer?.text !== "Message Logger"), historyCard(id)];
        // Written once per event, however many messages it deleted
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
        // A deleted message as it goes on. Phoenix already took your own off the screen: it comes back as a message,
        // without the nonce that would tie it to one being sent
        const comeBack = message => {
            if (mine(message)) {
                const { nonce: _nonce, ...kept } = deleted(message);
                return ctx.gateway.retype("MESSAGE_CREATE", { ...kept, embeds: (message.embeds ?? []).filter(embed => embed?.footer?.text !== "Message Logger") });
            }
            return ctx.gateway.retype("MESSAGE_UPDATE", deleted(message));
        };

        // Remembered where edits are compared, among the intercepts: plugins after this one change both alike, so a
        // message they changed doesn't read as edited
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
                // An update without the embeds would leave Discord's as they were; the card goes with the ones it had
                return { ...update, embeds: withHistoryCard(update.id, update.embeds ?? before.embeds) };
            }
            // An update that carries the text (an edit, or an embed arriving) would put the plain text back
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
            // One event goes on per event that came: a lone message is marked like any other; several stay as they were
            if (!rest.length && kept.length === 1) return comeBack(messages.get(kept[0]));
            return rest.length ? { ...bulk, ids: rest } : null;
        });
    }
});
