// Zero-Width Cleaner: invisible characters are used for tracking and for making text that copies strangely. This removes
// the common zero-width and bidi control characters from the messages you see.

export default definePlugin({
    name: "Zero-Width Cleaner",
    description: "Removes zero-width, bidi-control, and other invisible characters from messages you see.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "privacy",
    tags: [],
    settings: {
        bidi: { type: "boolean", default: true, description: "Also remove bidi control characters (they can reverse text)" },
        collapse: { type: "boolean", default: true, description: "Collapse the extra spaces left behind" }
    },
    start(ctx) {
        const base = /[\u200B-\u200F\u202A-\u202E\u2060-\u206F\uFEFF\u00AD]/g;
        const bidi = /[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/g;
        const clean = text => {
            if (typeof text !== "string" || !text) return text;
            let out = text.replace(base, "");
            if (ctx.settings.bidi) out = out.replace(bidi, "");
            if (ctx.settings.collapse) out = out.replace(/[ \t]{2,}/g, " ");
            return out;
        };
        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            const content = clean(message.content);
            if (content === message.content) return;
            return { ...message, content };
        });
        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            const content = clean(message.content);
            if (content === message.content) return;
            return { ...message, content };
        });
    }
});
