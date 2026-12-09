// ToneIndicators: Endcord's ToneIndicators on Phoenix. Tone indicators in messages you receive (/j, /srs, /gen and the
// rest, or your own) are spelled out next to them: "/j (Joking)". (Endcord shows the meaning as a tooltip; Phoenix draws
// messages itself, so it is written into the message as it arrives.) Code is left alone.

const defaultIndicators = new Map(
    Object.entries({
        j: "Joking", hj: "Half Joking", s: "Sarcastic", _sarc: "Sarcastic", gen: "Genuine", _g: "Genuine",
        genq: "Genuine Question", _gq: "Genuine Question", srs: "Serious", nsrs: "Non-Serious", pos: "Positive Connotation",
        _pc: "Positive Connotation", neu: "Neutral Connotation", neg: "Negative Connotation", _nc: "Negative Connotation",
        p: "Platonic", r: "Romantic", a: "Alterous", c: "Copypasta", l: "Lyrics", _ly: "Lyrics", lh: "Light-Hearted",
        nm: "Not Mad", lu: "A Little Upset", nbh: "Not Directed At Anybody Here", nay: "Not Directed At You",
        ay: "Directed At You", nsb: "Not Subtweeting", x: "Sexual Intent", _sx: "Sexual Intent", nx: "Non-Sexual Intent",
        _nsx: "Non-Sexual Intent", rh: "Rhetorical Question", _rt: "Rhetorical Question", t: "Teasing", ij: "Inside Joke",
        m: "Metaphorically", li: "Literally", hyp: "Hyperbole", ex: "Exaggeration", f: "Fake", q: "Quote", th: "Threat",
        cb: "Clickbait", ref: "Reference", nf: "Not Forced", nbr: "Not Being Rude", ot: "Off-Topic", nj: "Not Joking",
        naj: "Not A Joke"
    })
);

const escape = text => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

export default definePlugin({
    name: "ToneIndicators",
    description: "Show tooltips for tone indicators like /srs, /gen, etc. in sent messages.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    settings: {
        prefix: { type: "string", default: "/", description: "Prefix character(s) for tone indicators." },
        customIndicators: { type: "string", default: "", description: "Custom tone indicators (format: jk=Joking; srs=Serious)" }
    },
    start(ctx) {
        const custom = () => {
            const result = {};
            for (const entry of (ctx.settings.customIndicators || "").split("; ")) {
                const [key, ...rest] = entry.split("=");
                if (key && rest.length > 0) result[key.trim().toLowerCase()] = rest.join("=").trim();
            }
            return result;
        };
        const meaning = (text, customs) => {
            text = text.toLowerCase();
            return customs[text] || customs[`_${text}`] || defaultIndicators.get(text) || defaultIndicators.get(`_${text}`) || null;
        };
        const regexFor = customs => {
            const all = new Set();
            defaultIndicators.forEach((_, key) => all.add(key.replace(/^_/, "")));
            Object.keys(customs).forEach(key => all.add(key.replace(/^_/, "")));
            const escaped = Array.from(all).map(escape).sort((a, b) => b.length - a.length);
            const prefix = ctx.settings.prefix || "/";
            let escapedPrefix = escape(prefix);
            if (/[*_~`|]/.test(prefix)) escapedPrefix = `(?:\\\\${escapedPrefix}|${escapedPrefix})`;
            return new RegExp(`(^|\\s)(${escapedPrefix}(${escaped.join("|")}))(?=\\s|$|[^\\s\\w/])`, "giu");
        };
        const spell = text => {
            const customs = custom();
            const regex = regexFor(customs);
            return text.replace(regex, (match, space, written, indicator) => {
                const desc = meaning(indicator, customs);
                return desc ? `${space}${written} (${desc})` : match;
            });
        };
        // Outside code: ```blocks``` and `spans` stay as they are
        const outsideCode = content => content.split(/(```[\s\S]*?```|`[^`\n]*`)/g).map((part, i) => (i % 2 ? part : spell(part))).join("");
        const received = message => {
            if (typeof message.content !== "string" || !message.content.includes(ctx.settings.prefix || "/")) return;
            // Not your own: Discord puts a message's text in the edit box, and an edit would save the meanings into it
            if (message.author?.id && message.author.id === ctx.discord.me()?.id) return;
            const content = outsideCode(message.content);
            if (content !== message.content) return { ...message, content };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", received);
        ctx.gateway.intercept("MESSAGE_UPDATE", received);
    }
});
