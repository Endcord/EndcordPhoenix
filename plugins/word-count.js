const MAX_RECENT = 1024;
const id = value => typeof value === "string" && /^\d{1,20}$/.test(value);

export default definePlugin({
    apiVersion: 2,
    name: "WordCount",
    description: "Shows word and character counts for recent messages from their message menu",
    authors: [{ name: "rootpoi" }, { name: "kraethis" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Chat", "Utility", "new"],
    permissions: ["gateway-read", "ui-actions"],
    start(ctx) {
        const counts = new Map();
        if (!ctx.ui.contextMenu("message", { label: "Word Count" }, ({ id, channelId }) => {
            const count = counts.get(`${channelId}:${id}`);
            ctx.ui.toast(count ? `${count.words} ${count.words === 1 ? "word" : "words"}, ${count.characters} ${count.characters === 1 ? "character" : "characters"}` : "Word count hasn't been observed for this message.");
        })) return;

        // Keep only counts; the message text is never cached.
        const remember = message => {
            if (!id(message.id) || !id(message.channel_id) || typeof message.content !== "string") return;
            const key = `${message.channel_id}:${message.id}`;
            const words = message.content.match(/\S+/gu)?.length || 0;
            const characters = Array.from(message.content).length;
            counts.delete(key);
            counts.set(key, { words, characters });
            if (counts.size > MAX_RECENT) counts.delete(counts.keys().next().value);
        };
        ctx.gateway.on("MESSAGE_CREATE", remember);
        ctx.gateway.on("MESSAGE_UPDATE", remember);
        ctx.gateway.on("MESSAGE_DELETE", message => counts.delete(`${message.channel_id}:${message.id}`));
        ctx.gateway.on("MESSAGE_DELETE_BULK", message => {
            for (const id of message.ids || []) counts.delete(`${message.channel_id}:${id}`);
        });
        ctx.gateway.on("CHANNEL_DELETE", channel => {
            for (const key of counts.keys()) if (key.startsWith(`${channel.id}:`)) counts.delete(key);
        });
        ctx.gateway.on("READY", () => counts.clear());
    }
});
