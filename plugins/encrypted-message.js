// Same 400 techniques as Endcord's Electron build, so messages work both ways. Endcord uses a lock button and a message
// menu entry. Phoenix draws both itself, so here they are settings.

const MARKER = "\u200B\u200C\u200D";
const NOISE_CHARSETS = [
    "§¤¦¶†‡•‰™©®", "αβγδεζηθικλμ", "╔╗╚╝║═╬╠╣╦╩┼", "░▒▓█▄▀▐▌◆◇○●", "∀∂∃∅∆∇∈∏∑∞∝√", "①②③④⑤⑥⑦⑧⑨⑩⑪",
    "ⒶⒷⒸⒹⒺⒻⒼⒽⒾⒿⓀ", "♠♣♦♥♤♧♢♡★☆✦", "♈♉♊♋♌♍♎♏♐♑♒♓", "☀☁☂☃❿❀❁❂❃❄❅", "⚀⚁⚂⚃⚄⚅◐◑◒◓◔",
    "▲△▴▵▶▷▸▹►▻▼▽", "⊕⊖⊗⊘⊙⊚⊛⊜⊝⊞⊟", "←→↑↓↔↕↖↗↘↙↚↛", "⌐¬√∛∜∝∞∟∠∡∢∣", "₠₡₢₣₤₥₦₧₨₩₪₫",
    "♩♪♫♬♭♮♯◊♦◈◇", "≈≉≊≋≌≍≎≏≐≑≒≓", "⊛⊕⊗⊘⊙⊚⊜⊝⊞⊟⟐", "✕✖✗✘✙✚✛✜✝✞✟", "☰☱☲☳☴☵☶☷⚊⚋⚌"
];

function seededRng(seed) {
    return () => {
        seed = (seed + 0x6d2b79f5) | 0;
        let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
        t ^= t + Math.imul(t ^ (t >>> 7), 61 | t);
        return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
}

function makeSBox(rng) {
    const sbox = new Uint8Array(256);
    for (let i = 0; i < 256; i++) sbox[i] = i;
    for (let i = 255; i > 0; i--) {
        const j = Math.floor(rng() * (i + 1));
        [sbox[i], sbox[j]] = [sbox[j], sbox[i]];
    }
    return sbox;
}

function invertSBox(sbox) {
    const inv = new Uint8Array(256);
    for (let i = 0; i < 256; i++) inv[sbox[i]] = i;
    return inv;
}

// The engine has no TextEncoder. Bytes that aren't valid UTF-8 decode to null.
const utf8 = text => Uint8Array.from(unescape(encodeURIComponent(text)), char => char.charCodeAt(0));
function fromUtf8(bytes) {
    try {
        return decodeURIComponent(escape(String.fromCharCode(...bytes)));
    } catch {
        return null;
    }
}

function encrypt(plaintext, technique) {
    const raw = utf8(`NC:${plaintext}`);
    const base = (technique + 1) * 7919 + 31337;
    const xorRng = seededRng(base);
    const sbox = makeSBox(seededRng(base + 65537));
    const noiseRng = seededRng(base + 99991);
    const charset = NOISE_CHARSETS[technique % NOISE_CHARSETS.length];
    let hex = "";
    for (let i = 0; i < raw.length; i++) {
        const substituted = sbox[raw[i] ^ Math.floor(xorRng() * 256)];
        hex += substituted.toString(16).padStart(2, "0");
        if (noiseRng() < 0.35) hex += charset[Math.floor(noiseRng() * charset.length)];
    }
    return MARKER + hex;
}

// Cached because rebuilding all 400 for every message ran past a plugin's per-message time limit
const inverses = new Array(400);
const inverseOf = technique => (inverses[technique] ??= invertSBox(makeSBox(seededRng((technique + 1) * 7919 + 31337 + 65537))));

function cipherBytes(ciphertext) {
    if (!ciphertext.startsWith(MARKER)) return null;
    const stripped = ciphertext.slice(3).replace(/[^0-9a-fA-F]/g, "");
    if (stripped.length < 6 || stripped.length % 2 !== 0) return null;
    const bytes = new Uint8Array(stripped.length / 2);
    for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(stripped.slice(i * 2, i * 2 + 2), 16);
    return bytes;
}

function decryptBytes(bytes, technique) {
    const xorRng = seededRng((technique + 1) * 7919 + 31337);
    const inv = inverseOf(technique);
    const plain = new Uint8Array(bytes.length);
    for (let i = 0; i < bytes.length; i++) {
        plain[i] = inv[bytes[i]] ^ Math.floor(xorRng() * 256);
        // A wrong technique shows in the first three bytes, which must be "NC:"
        if (i === 2 && (plain[0] !== 0x4e || plain[1] !== 0x43 || plain[2] !== 0x3a)) return null;
    }
    const text = fromUtf8(plain);
    return text?.startsWith("NC:") ? text.slice(3) : null;
}

function autoDecrypt(ciphertext) {
    const bytes = cipherBytes(ciphertext);
    if (!bytes) return null;
    for (let t = 0; t < 400; t++) {
        const result = decryptBytes(bytes, t);
        if (result !== null) return { text: result, technique: t };
    }
    return null;
}

export default definePlugin({
    apiVersion: 2,
    name: "Legacy Message Obfuscation",
    description: "Obscures messages for Endcord compatibility. NOT encryption: anyone can decode them; do not use for secrets.",
    authors: [{ name: "vpg" }],
    version: "1.0.0",
    category: "messages",
    warning: "This is reversible obfuscation, not encryption. It provides no confidentiality.",
    tags: ["Chat"],
    permissions: ["gateway-write", "requests", "ui-actions"],
    settings: {
        encrypt: { type: "boolean", default: false, description: "Obfuscate messages you send (not secure)" },
        technique: { type: "number", default: 0, min: 0, max: 399, description: "Obfuscation technique (0-399; no secret key)" },
        decryptIncoming: { type: "boolean", default: true, description: "Show decoded text under obfuscated messages" }
    },
    start(ctx) {
        // Build every table during start so no message has to wait for them
        if (ctx.settings.decryptIncoming) for (let t = 0; t < 400; t++) inverseOf(t);
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, request => {
            const content = request.body?.content;
            if (!ctx.settings.encrypt || typeof content !== "string" || content.trim().length === 0 || content.startsWith(MARKER)) return;
            const technique = Math.max(0, Math.min(399, Math.floor(ctx.settings.technique)));
            const encrypted = encrypt(content, technique);
            if (encrypted.length > 2000) {
                ctx.ui.toast(`Message too long to obfuscate (${encrypted.length}/2000)`);
                // Empty content makes Discord send nothing, which is how Endcord cancels
                return { ...request, body: { ...request.body, content: "" } };
            }
            return { ...request, body: { ...request.body, content: encrypted } };
        });
        const received = message => {
            if (!ctx.settings.decryptIncoming || typeof message.content !== "string" || !message.content.startsWith(MARKER)) return;
            const found = autoDecrypt(message.content.split("\n")[0]);
            if (!found) return;
            // Your own get a card instead, since Discord puts the text in the edit box and an edit would send it unencrypted
            if (message.author?.id && message.author.id === ctx.discord.me()?.id) {
                const card = { type: "rich", description: found.text, color: 0x80848e, footer: { text: `Decoded (not secure), technique ${found.technique}` } };
                const embeds = (Array.isArray(message.embeds) ? message.embeds : []).filter(embed => !embed?.footer?.text?.startsWith("Decoded (not secure), technique ") && !embed?.footer?.text?.startsWith("Decrypted, technique "));
                return { ...message, embeds: [...embeds, card] };
            }
            return { ...message, content: `${message.content}\n${found.text}\n-# (decoded, not secure, technique ${found.technique})` };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", received);
        ctx.gateway.intercept("MESSAGE_UPDATE", received);
    }
});
