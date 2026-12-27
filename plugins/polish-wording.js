// Each contraction with and without its apostrophe, for fixing and expanding
const CONTRACTIONS = {
    "wasn't": "was not", "can't": "cannot", "don't": "do not", "won't": "will not", "isn't": "is not", "aren't": "are not",
    "haven't": "have not", "hasn't": "has not", "hadn't": "had not", "doesn't": "does not", "didn't": "did not",
    "shouldn't": "should not", "wouldn't": "would not", "couldn't": "could not", "that's": "that is", "what's": "what is",
    "there's": "there is", "how's": "how is", "where's": "where is", "when's": "when is", "who's": "who is", "why's": "why is",
    "you'll": "you will", "i'll": "I will", "they'll": "they will", "it'll": "it will", "i'm": "I am", "you're": "you are",
    "they're": "they are", "he's": "he is", "she's": "she is", "i've": "I have", "you've": "you have", "we've": "we have",
    "they've": "they have", "you'd": "you would", "he'd": "he would", "she'd": "she would", "it'd": "it would",
    "we'd": "we would", "they'd": "they would", "y'all": "you all", "here's": "here is"
};
// Without their apostrophe these are words of their own ("I feel ill", "a shed"), so they're left alone
const REAL_WORDS = new Set(["ill", "shed", "wed", "hed", "wont"]);
const WITHOUT_APOSTROPHE = Object.fromEntries(
    Object.keys(CONTRACTIONS)
        .map(contraction => [contraction.replace(/'/g, ""), contraction])
        .filter(([bare]) => !REAL_WORDS.has(bare))
);
const MISSING = new RegExp(`\\b(${Object.keys(WITHOUT_APOSTROPHE).join("|")})\\b`, "gi");
const EXPANDABLE = new RegExp(`\\b(${Object.keys(CONTRACTIONS).join("|")})\\b`, "gi");
// Splits after . ? ! (not inside "e.g.", "Mr." or "...") and at line breaks, keeping the separators
const SENTENCE_BREAK = /((?<!\w\.\w.)(?<!\b[A-Z][a-z]\.)(?<![A-Z]\.)(?<!\.)(?<=[.?!])\s+|\n+)/;
const LINK_AT_END = /https?:\/\/\S+$|www\.\S+$/;

/** `replacement` with the letter case of `original`, letter by letter, the last case carrying on */
function sameCase(replacement, original) {
    const upper = [...original].filter(char => /[a-zA-Z]/.test(char)).map(char => char === char.toUpperCase());
    let at = 0;
    let out = "";
    for (const char of replacement) {
        if (!/[a-zA-Z]/.test(char)) {
            out += char;
            continue;
        }
        out += upper[at] ? char.toUpperCase() : char.toLowerCase();
        if (at < upper.length - 1) at++;
    }
    return out;
}

const fixApostrophes = text => text.replace(MISSING, word => sameCase(WITHOUT_APOSTROPHE[word.toLowerCase()] ?? word, word));
const expand = text => text.replace(EXPANDABLE, word => sameCase(CONTRACTIONS[word.toLowerCase()] ?? word, word));

function capitalize(text, blocked) {
    let out = "";
    for (const part of text.split(SENTENCE_BREAK)) {
        if (!part) continue;
        if (SENTENCE_BREAK.test(part) || part.trim() === "") {
            out += part;
            continue;
        }
        const first = part.match(/^\s*([\w'-]+)/)?.[1]?.toLowerCase() ?? "";
        out += blocked.includes(first) || part.startsWith("http") ? part : part.replace(/^(\s*)(\S)/, (_, space, char) => space + char.toUpperCase());
    }
    return out.replace(/\bi\b(?!\s+is\b)(?=['\s]|$)/g, "I");
}

function addPeriods(text) {
    const lines = text.split("\n");
    return lines
        .map((line, index) => {
            const trimmed = line.trimEnd();
            if (!trimmed) return index < lines.length - 1 ? "" : null;
            return /[A-Za-z0-9]$/.test(trimmed) && !LINK_AT_END.test(trimmed) ? `${trimmed}.` : trimmed;
        })
        .filter(line => line !== null)
        .join("\n");
}

export default definePlugin({
    apiVersion: 2,
    name: "PolishWording",
    description: "Fixes apostrophes, capitals and punctuation in messages you send and edit",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat"],
    permissions: ["requests"],
    settings: {
        quickDisable: { type: "boolean", default: false, description: "Pause all changes to messages" },
        blockedWords: { type: "string", default: "", description: "Words not to capitalize, separated by commas" },
        fixApostrophes: { type: "boolean", default: true, description: "Add missing apostrophes to contractions" },
        expandContractions: { type: "boolean", default: false, description: "Expand contractions" },
        fixCapitalization: { type: "boolean", default: false, description: "Capitalize sentences" },
        fixPunctuation: { type: "boolean", default: false, description: "End sentences with a period" },
        fixPunctuationFrequency: { type: "number", default: 100, min: 0, max: 100, description: "How often to add a period, in percent" }
    },
    start(ctx) {
        const polish = input => {
            const s = ctx.settings;
            // Code, links and <...> tokens stay as typed
            const code = [];
            let text = input.replace(/```[\s\S]*?```|`[\s\S]*?`|https?:\/\/\S+|<[^<>\s]+>/g, block => {
                code.push(block);
                return `__CODE_BLOCK_${code.length - 1}__`;
            });
            // Fixed first, so a contraction missing its apostrophe can be expanded too
            if (s.fixApostrophes || s.expandContractions) text = fixApostrophes(text);
            if (s.fixCapitalization) {
                const blocked = s.blockedWords.split(/,\s?/).filter(Boolean).map(word => word.toLowerCase());
                text = capitalize(text, blocked);
            }
            if (s.fixPunctuation && Math.random() * 100 < s.fixPunctuationFrequency) text = addPeriods(text);
            if (s.expandContractions) text = expand(text);
            return text.replace(/__CODE_BLOCK_(\d+)__/g, (_, index) => code[Number(index)]);
        };

        const handle = request => {
            const content = request.body?.content;
            if (ctx.settings.quickDisable || typeof content !== "string" || !content) return;
            const polished = polish(content);
            if (polished !== content) return { ...request, body: { ...request.body, content: polished } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, handle);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, handle);
    },
    stop() {}
});
