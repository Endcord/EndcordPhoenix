// Reaction Tracker: reactions to your messages are easy to miss in a busy channel. This keeps the ones on your messages,
// with the emoji and who added it, and can watch every reaction if you prefer.

export default definePlugin({
    name: "Reaction Tracker",
    description: "Notifies you about reactions to your messages and keeps a history of who reacted with what.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "messages",
    tags: [],
    settings: {
        onlyMine: { type: "boolean", default: true, description: "Only track reactions to your own messages" },
        toast: { type: "boolean", default: true, description: "Notify when someone reacts to your message" },
        history: { type: "number", default: 250, min: 20, max: 2000, description: "How many reactions to keep" }
    },
    start(ctx) {
        let mine = new Set();
        const messages = new Map();
        const emojiOf = emoji => emoji?.id ? (emoji.animated ? `a:${emoji.name}` : `:${emoji.name}:`) : (emoji?.name ?? "?");
        const label = emoji => {
            if (!emoji) return "?";
            return emoji.id ? `<${emoji.animated ? "a" : ""}:${emoji.name}:${emoji.id}>` : emoji.name;
        };
        ctx.gateway.on("READY", () => {
            mine = new Set();
            messages.clear();
        });
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (!message?.author?.id) return;
            const me = ctx.discord.me();
            if (me && message.author.id === me.id) {
                mine.add(message.id);
                messages.set(message.id, { channelId: message.channel_id, guildId: message.guild_id ?? null, content: String(message.content ?? "").slice(0, 160) });
                while (mine.size > 2000) {
                    const oldest = mine.values().next().value;
                    mine.delete(oldest);
                    messages.delete(oldest);
                }
            }
        });
        const record = reaction => {
            if (!reaction?.message_id || !reaction.emoji) return;
            const tracked = mine.has(reaction.message_id);
            if (ctx.settings.onlyMine && !tracked) return;
            const me = ctx.discord.me();
            if (me && reaction.user_id === me.id) return;
            const known = messages.get(reaction.message_id) ?? { channelId: reaction.channel_id ?? null, guildId: reaction.guild_id ?? null, content: "" };
            if (ctx.settings.toast) {
                ctx.ui.toast(`Someone reacted ${label(reaction.emoji)} to your message`);
            }
            const list = ctx.storage.get("reactions") ?? [];
            list.push({ messageId: reaction.message_id, channelId: known.channelId, guildId: known.guildId, userId: reaction.user_id ?? null, emoji: reaction.emoji.name ?? emojiOf(reaction.emoji), emojiId: reaction.emoji.id ?? null, animated: Boolean(reaction.emoji.animated), content: known.content, at: new Date().toISOString() });
            ctx.storage.set("reactions", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("MESSAGE_REACTION_ADD", record);
        // A removed reaction is not a notification; it is only interesting for the count in the panel.
        ctx.gateway.on("MESSAGE_REACTION_REMOVE", reaction => {
            const list = ctx.storage.get("reactions") ?? [];
            const at = list.findIndex(item => item.messageId === reaction.message_id && item.userId === reaction.user_id && item.emoji === (reaction.emoji?.name ?? ""));
            if (at < 0) return;
            list[at].removedAt = new Date().toISOString();
            ctx.storage.set("reactions", list);
        });
    }
});
