// Message Logger: what others delete stays on screen, marked as deleted, and an edited message shows what it said
// before. It covers messages that arrived while Discord was open, because those are the ones Endcord saw arrive;
// history loaded from before isn't remembered yet.

const DELETED = "-# 🗑️ deleted";

export default definePlugin({
    name: "Message Logger",
    description: "Keeps messages others delete on screen, marked as deleted, and shows what edited messages said before.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "messages",
    tags: ["popular"],
    settings: {
        keepDeleted: { type: "boolean", default: true, description: "Keep deleted messages on screen, marked as deleted" },
        showEdits: { type: "boolean", default: true, description: "Show the earlier text under an edited message" },
        ignoreBots: { type: "boolean", default: true, description: "Leave messages from bots alone" },
        ignoreSelf: { type: "boolean", default: true, description: "Leave your own messages alone" },
        remember: { type: "number", default: 2000, min: 100, max: 20000, description: "How many recent messages to remember" },
        history: { type: "number", default: 200, min: 0, max: 2000, description: "How many deleted messages to keep in the log" }
    },
    start(ctx) {
        // id -> the message as Discord last sent it, never with our marks in it
        const messages = new Map();
        // id -> earlier versions of its text, oldest first
        const edits = new Map();
        let me = null;

        const remember = message => {
            messages.delete(message.id);
            messages.set(message.id, message);
            while (messages.size > ctx.settings.remember) {
                const oldest = messages.keys().next().value;
                messages.delete(oldest);
                edits.delete(oldest);
            }
        };
        const leftAlone = message => {
            if (!message?.author) return true;
            if (ctx.settings.ignoreBots && message.author.bot) return true;
            me ??= ctx.discord.me();
            return Boolean(ctx.settings.ignoreSelf && me && message.author.id === me.id);
        };
        const oneLine = text => (text ?? "").split("\n").map(line => line.trim()).filter(Boolean).join(" ").slice(0, 300) || "(no text)";
        const log = message => {
            if (ctx.settings.history <= 0) return;
            const deleted = ctx.storage.get("deleted") ?? [];
            deleted.push({
                id: message.id,
                channelId: message.channel_id,
                guildId: message.guild_id ?? null,
                author: { id: message.author.id, username: message.author.username },
                content: message.content,
                deletedAt: new Date().toISOString()
            });
            ctx.storage.set("deleted", deleted.slice(-ctx.settings.history));
        };

        ctx.gateway.on("MESSAGE_CREATE", remember);

        ctx.gateway.intercept("MESSAGE_UPDATE", update => {
            const before = messages.get(update.id);
            if (!before) {
                if (update.author) remember(update);
                return;
            }
            remember({ ...before, ...update });
            if (!ctx.settings.showEdits || update.content === undefined || update.content === before.content || leftAlone(before)) return;
            const earlier = [...(edits.get(update.id) ?? []), before.content].slice(-3);
            edits.set(update.id, earlier);
            const notes = earlier.map(text => `-# ✏️ was: ${oneLine(text)}`).join("\n");
            return { ...update, content: `${update.content}\n${notes}` };
        });

        ctx.gateway.intercept("MESSAGE_DELETE", deletion => {
            if (!ctx.settings.keepDeleted) return;
            const message = messages.get(deletion.id);
            if (!message || leftAlone(message)) return;
            log(message);
            const notes = (edits.get(message.id) ?? []).map(text => `-# ✏️ was: ${oneLine(text)}`);
            const content = [message.content, ...notes, DELETED].filter(Boolean).join("\n");
            return ctx.gateway.retype("MESSAGE_UPDATE", { ...message, content });
        });

        ctx.gateway.intercept("MESSAGE_DELETE_BULK", bulk => {
            if (!ctx.settings.keepDeleted) return;
            const kept = bulk.ids.filter(id => messages.has(id) && !leftAlone(messages.get(id)));
            if (!kept.length) return;
            kept.forEach(id => log(messages.get(id)));
            const ids = bulk.ids.filter(id => !kept.includes(id));
            return ids.length ? { ...bulk, ids } : null;
        });
    }
});
