// Zalgo Cleaner: repeated combining marks turn a word into a wall of noise. This keeps normal accents and drops the stacked
// marks that make text unreadable.

export default definePlugin({
    name: "Zalgo Cleaner",
    description: "Tames zalgo text by removing stacked combining marks while keeping ordinary accents.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "messages",
    tags: [],
    settings: {
        keep: { type: "number", default: 1, min: 0, max: 3, description: "How many combining marks in a row to keep" }
    },
    start(ctx) {
        const clean = text => {
            if (typeof text !== "string" || !text) return text;
            let run = 0;
            let out = "";
            for (const char of text) {
                const code = char.codePointAt(0) ?? 0;
                const mark = (code >= 0x0300 && code <= 0x036f) || (code >= 0x1ab0 && code <= 0x1aff) || (code >= 0x1dc0 && code <= 0x1dff) || (code >= 0x20d0 && code <= 0x20ff) || (code >= 0xfe20 && code <= 0xfe2f);
                if (mark) {
                    run += 1;
                    if (run > ctx.settings.keep) continue;
                } else {
                    run = 0;
                }
                out += char;
            }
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
