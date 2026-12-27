// Only messages that arrived while Discord was open are known. Phoenix removes your own deleted messages before the event comes, so those are sent back
// as new messages, and your own edit history goes in a card so it stays out of the edit box.

const REMEMBER = 5000;
const LOGGED = 200;
const VERSIONS = 10;
// messages only you can see, which Discord removes by itself
const EPHEMERAL = 64;

export default definePlugin({
    apiVersion: 2,
    name: "Message Logger",
    description: "Keep deleted messages and view edit history.",
    authors: [{ name: "Endcord" }],
    version: "2.1.0",
    category: "messages",
    tags: ["popular", "Chat", "Utility"],
    permissions: ["gateway-read", "gateway-write", "ui-actions"],
    settings: {
        logDeletes: { type: "boolean", default: true, description: "Keep deleted messages" },
        retentionDays: { type: "number", default: 0, min: 0, max: 365, description: "Delete saved history older than this many days (0 = no expiry)", note: "Setting a nonzero value permanently removes expired saved records." },
        deleteStyle: {
            type: "select",
            default: "text",
            description: "Deleted message style",
            options: [
                { label: "Red text", value: "text" },
                { label: "Marked", value: "label" },
                { label: "Crossed out", value: "strike" }
            ]
        },
        logEdits: { type: "boolean", default: true, description: "Show edit history" },
        ignoreBots: { type: "boolean", default: false, description: "Ignore bots" },
        ignoreSelf: { type: "boolean", default: false, description: "Ignore your own messages" },
        ignoreUsers: { type: "string", default: "", description: "Ignored user IDs", placeholder: "Separate IDs with commas" },
        ignoreChannels: { type: "string", default: "", description: "Ignored channel IDs", placeholder: "Separate IDs with commas" },
        ignoreGuilds: { type: "string", default: "", description: "Ignored server IDs", placeholder: "Separate IDs with commas" }
    },
    actions: {
        clearSaved: { label: "Clear saved history", description: "Forget deleted messages saved on disk. Messages on screen stay." }
    },
    start(ctx) {
        ctx.ui.onAction("clearSaved", () => {
            ctx.storage.delete("deleted");
            ctx.ui.toast("Saved message history cleared");
        });
        // id -> message as Discord last sent it, without our marks
        const messages = new Map();
        // id -> earlier texts, oldest first
        const versions = new Map();
        const deletedHighlights = new Map();
        const nativeTint = new Set();
        const pending = new Map();
        // thread id -> parent channel, so ignoring a channel covers its threads
        const parents = new Map();
        let me = null;

        const publish = message => ctx.ui.historyState?.(
            message.id, message.channel_id, deletedHighlights.has(message.id), versions.has(message.id)
        );
        const remember = message => {
            messages.delete(message.id);
            messages.set(message.id, message);
            while (messages.size > REMEMBER) {
                const oldest = messages.keys().next().value;
                const evicted = messages.get(oldest);
                messages.delete(oldest);
                versions.delete(oldest);
                deletedHighlights.delete(oldest);
                nativeTint.delete(oldest);
                publish(evicted);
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
        const deleted = (message, highlight = true, preview = false) => {
            const style = ctx.settings.deleteStyle;
            const content = message.content ?? "";
            const red = Boolean(highlight && style === "text" && content);
            const native = preview ? nativeTint.has(message.id) : ctx.ui.markDeleted?.(message.id, red);
            if (!preview && red && native) nativeTint.add(message.id);
            const text = highlight && style === "strike" ? crossed(content) : content;
            const label = highlight && !(red && native) ? "-# (deleted)" : "";
            return { ...message, content: [withVersions(message.id, text), label].filter(Boolean).join("\n") };
        };
        // your own history goes in a card, since Discord puts your message's text in the edit box
        const historyCard = id => ({
            type: "rich",
            color: 0x80848e,
            description: (versions.get(id) ?? []).map(oneLine).filter(Boolean).map(old => `${old} (edited)`).join("\n").slice(0, 4000),
            footer: { text: "Message Logger" }
        });
        const withHistoryCard = (id, embeds) => [...(embeds ?? []).filter(embed => embed?.footer?.text !== "Message Logger"), historyCard(id)];
        const retainRecent = entries => {
            const days = Math.min(365, Math.max(0, Math.floor(Number(ctx.settings.retentionDays) || 0)));
            if (!days) return entries;
            const cutoff = Date.now() - days * 86_400_000;
            return entries.filter(entry => {
                const timestamp = Date.parse(entry?.deletedAt);
                return Number.isFinite(timestamp) && timestamp >= cutoff;
            });
        };
        const pruneSaved = () => {
            try {
                const saved = ctx.storage.get("deleted");
                if (!Array.isArray(saved)) return;
                const recent = retainRecent(saved);
                if (recent.length !== saved.length) ctx.storage.set("deleted", recent);
            } catch {
                ctx.log.warn("Could not apply saved message retention");
            }
        };
        // If a nonzero retention period was explicitly selected, enforce it when starting or changing the setting.
        pruneSaved();
        ctx.onSettingsChange(key => { if (key === "retentionDays") pruneSaved(); });
        setInterval(pruneSaved, 60 * 60 * 1000);
        // one storage write per event, however many messages it deleted
        const log = gone => {
            try {
                const kept = [...(ctx.storage.get("deleted") ?? [])];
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
                ctx.storage.set("deleted", retainRecent(kept).slice(-LOGGED));
            } catch (error) {
                ctx.log.error("Could not save deleted messages: " + error.message);
                ctx.ui.toast("Deleted messages could not be saved to disk.");
            }
        };
        // Phoenix already removed your own, so it comes back as a new message, without the nonce that would tie it to a
        // pending send
        const comeBack = message => {
            const highlight = deletedHighlights.get(message.id);
            if (mine(message)) {
                const { nonce: _nonce, ...kept } = deleted(message, highlight);
                return ctx.gateway.retype("MESSAGE_CREATE", { ...kept, embeds: (message.embeds ?? []).filter(embed => embed?.footer?.text !== "Message Logger") });
            }
            return ctx.gateway.retype("MESSAGE_UPDATE", deleted(message, highlight));
        };

        // A queued frame can expire or be discarded on reconnect. Keep the original
        // history until the native receiver has returned for this exact ticket.
        const commit = ({ action, message, gone, highlight }) => {
            const id = message.id;
            if (messages.get(id) !== message) return;
            if (action === "toggle") {
                deletedHighlights.set(id, highlight);
                deleted(message, highlight);
                return;
            }
            if (gone) {
                try {
                    const saved = ctx.storage.get("deleted") ?? [];
                    ctx.storage.set("deleted", saved.filter(entry => entry.id !== id || entry.channelId !== message.channel_id));
                } catch (error) {
                    ctx.log.error("Could not remove saved history: " + error.message);
                    ctx.ui.toast("The message was removed from view, but its saved history could not be erased.");
                    return;
                }
                deletedHighlights.delete(id);
                nativeTint.delete(id);
                messages.delete(id);
                ctx.ui.markDeleted?.(id, false);
            }
            versions.delete(id);
            publish(message);
        };

        ctx.ui.onAction("messageHistory", ({ action, id, channelId, ticket }) => {
            if (action === "delivered") {
                const operation = pending.get(ticket);
                if (!operation) return;
                pending.delete(ticket);
                clearTimeout(operation.timer);
                commit(operation);
                return;
            }
            const message = messages.get(id);
            if (!message || message.channel_id !== channelId) return;
            const gone = deletedHighlights.has(id);
            const edited = versions.has(id);
            if (action === "menu") return { gone, edited };
            if (Array.from(pending.values()).some(operation => operation.message.id === id)) return;
            const operation = { action, message, gone, highlight: !deletedHighlights.get(id) };
            const change = { id, channel_id: channelId };
            if (action === "toggle" && gone) {
                change.content = deleted(message, operation.highlight, true).content;
            } else if (action === "remove" && (gone || edited)) {
                if (!gone) {
                    change.content = message.content ?? "";
                    if (mine(message)) change.embeds = (message.embeds ?? []).filter(embed => embed?.footer?.text !== "Message Logger");
                }
            } else return;
            const receipt = ctx.ui.changeLoggedMessage?.(action === "remove" && gone, change);
            if (!receipt) {
                ctx.ui.toast("Could not update message history.");
                return;
            }
            if (receipt === "applied") {
                commit(operation);
                return;
            }
            operation.timer = setTimeout(() => {
                if (pending.delete(receipt)) ctx.ui.toast("Message history was kept because delivery was not confirmed.");
            }, 6000);
            pending.set(receipt, operation);
        });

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
            publish(messages.get(update.id));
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
            if (!deletedHighlights.has(message.id)) deletedHighlights.set(message.id, true);
            publish(message);
            return comeBack(message);
        });

        ctx.gateway.intercept("MESSAGE_DELETE_BULK", bulk => {
            if (!ctx.settings.logDeletes) return;
            const kept = (Array.isArray(bulk.ids) ? bulk.ids : []).filter(id => messages.has(id) && !ignored(messages.get(id)));
            if (!kept.length) return;
            log(kept.map(id => messages.get(id)));
            for (const id of kept) {
                if (!deletedHighlights.has(id)) deletedHighlights.set(id, true);
                publish(messages.get(id));
            }
            const rest = bulk.ids.filter(id => !kept.includes(id));
            // A lone deletion can replace the whole event. The rest keep their existing content.
            if (!rest.length && kept.length === 1) return comeBack(messages.get(kept[0]));
            if (ctx.settings.deleteStyle === "text") {
                for (const id of kept) ctx.ui.markDeleted?.(id, deletedHighlights.get(id));
            }
            return rest.length ? { ...bulk, ids: rest } : null;
        });
    }
});
