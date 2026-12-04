// Keyword Filter: messages with words you don't want to see are removed, or folded into a one-line notice.

export default definePlugin({
    name: "Keyword Filter",
    description: "Hides messages that contain words or patterns you pick.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "filters",
    tags: ["popular"],
    settings: {
        words: { type: "string", default: "", description: "Words to filter, one per line or separated by commas" },
        match: {
            type: "select",
            default: "word",
            description: "How a word matches",
            options: [
                { label: "Whole word", value: "word" },
                { label: "Anywhere in the text", value: "anywhere" },
                { label: "Regular expressions", value: "regex" }
            ]
        },
        caseSensitive: { type: "boolean", default: false, description: "Tell upper and lower case apart" },
        action: {
            type: "select",
            default: "collapse",
            description: "What happens to a matching message",
            options: [
                { label: "Fold it into a notice", value: "collapse" },
                { label: "Remove it", value: "remove" }
            ]
        },
        ignoreSelf: { type: "boolean", default: true, description: "Never filter your own messages" }
    },
    start(ctx) {
        let compiled = null;
        let compiledFrom = null;

        const escape = text => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
        const pattern = () => {
            const key = JSON.stringify([ctx.settings.words, ctx.settings.match, ctx.settings.caseSensitive]);
            if (key === compiledFrom) return compiled;
            compiledFrom = key;
            const words = ctx.settings.words.split(/[\n,]/).map(word => word.trim()).filter(Boolean);
            compiled = null;
            if (!words.length) return null;
            const flags = ctx.settings.caseSensitive ? "u" : "iu";
            try {
                const parts = words.map(word => {
                    if (ctx.settings.match === "regex") return `(?:${word})`;
                    if (ctx.settings.match === "word") return `(?<![\\p{L}\\p{N}_])${escape(word)}(?![\\p{L}\\p{N}_])`;
                    return escape(word);
                });
                compiled = new RegExp(parts.join("|"), flags);
            } catch (error) {
                ctx.log.warn(`a filter word isn't a valid pattern, so nothing is filtered: ${error.message}`);
            }
            return compiled;
        };
        const matches = message => {
            if (typeof message.content !== "string") return false;
            if (ctx.settings.ignoreSelf && message.author && message.author.id === ctx.discord.me()?.id) return false;
            return pattern()?.test(message.content) ?? false;
        };
        const folded = message => ({ ...message, content: "-# 🙈 hidden by Keyword Filter", embeds: [], attachments: [] });

        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            if (!matches(message)) return;
            return ctx.settings.action === "remove" ? null : folded(message);
        });

        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            if (!matches(message)) return;
            if (ctx.settings.action === "collapse") return folded(message);
            return ctx.gateway.retype("MESSAGE_DELETE", { id: message.id, channel_id: message.channel_id, guild_id: message.guild_id });
        });
    }
});
