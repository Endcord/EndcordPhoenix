// Word Frequency: what people actually talk about, as a word count. It keeps counters only, drops links and mentions, and
// stops growing at a fixed vocabulary.

const STOP = new Set("the and for you are but not with this that have from your they will can all has was what when who how why just like get got its it's im i'm dont don't did didnt doesn't are is be been being to of in on at as or by an a i we our us he she him her his hers them their there here out up down off over under again then once very too also about into than so if no yes ok okay lol lmao".split(" "));

export default definePlugin({
    name: "Word Frequency",
    description: "Counts the words people use most, with links, mentions, and common filler left out.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "data",
    tags: ["new"],
    settings: {
        limit: { type: "number", default: 500, min: 50, max: 5000, description: "How many different words to keep" },
        keepMessages: { type: "boolean", default: false, description: "Count each word once per message instead of once per use" }
    },
    stop() {
        if (this?._flush) this._flush(true);
    },
    start(ctx) {
        let words = ctx.storage.get("words") ?? {};
        let total = ctx.storage.get("total") ?? 0;
        let dirty = 0;
        const flush = force => {
            if (!dirty && !force) return;
            dirty = 0;
            ctx.storage.set("words", words);
            ctx.storage.set("total", total);
            ctx.storage.set("updatedAt", new Date().toISOString());
        };
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (typeof message.content !== "string" || !message.content) return;
            const text = message.content
                .replace(/https?:\/\/\S+/gi, " ")
                .replace(/<a?:[\w~]+:\d+>/g, " ")
                .replace(/<@[!&]?\d+>/g, " ")
                .replace(/<#\d+>/g, " ")
                .toLowerCase()
                .replace(/[^\p{L}\p{N}']+/gu, " ");
            const seen = new Set();
            for (const word of text.split(/\s+/)) {
                const clean = word.replace(/^'+|'+$/g, "");
                if (clean.length < 3 || clean.length > 32 || STOP.has(clean) || /^\d+$/.test(clean)) continue;
                if (ctx.settings.keepMessages) {
                    if (seen.has(clean)) continue;
                    seen.add(clean);
                }
                words[clean] = (words[clean] ?? 0) + 1;
                total += 1;
            }
            const keys = Object.keys(words);
            if (keys.length > ctx.settings.limit) {
                keys.sort((a, b) => words[a] - words[b]);
                for (const key of keys.slice(0, keys.length - ctx.settings.limit)) delete words[key];
            }
            dirty += 1;
            if (dirty >= 15) flush();
        });
        this._flush = flush;
        ctx.log.info(`word counter ready with ${Object.keys(words).length} word(s)`);
    }
});
