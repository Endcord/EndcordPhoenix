// EncryptedMessage: Endcord's EncryptedMessage on Phoenix, the same 400 techniques, so messages go both ways with
// Endcord's Electron version. With "Encrypt what I send" on, your messages go out encrypted with your technique; an
// encrypted message you receive shows its text under it, its technique found by trying all 400. (Endcord toggles it with
// a lock in the chat bar and decrypts from the message menu; Phoenix draws both itself, so here they are the switches.)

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

// UTF-8 both ways (this engine has no TextEncoder); a byte sequence that isn't UTF-8 decodes to null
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

function decrypt(ciphertext, technique) {
    if (!ciphertext.startsWith(MARKER)) return null;
    const stripped = ciphertext.slice(3).replace(/[^0-9a-fA-F]/g, "");
    if (stripped.length < 2 || stripped.length % 2 !== 0) return null;
    const bytes = new Uint8Array(stripped.length / 2);
    for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(stripped.slice(i * 2, i * 2 + 2), 16);
    const base = (technique + 1) * 7919 + 31337;
    const xorRng = seededRng(base);
    const inv = invertSBox(makeSBox(seededRng(base + 65537)));
    const plain = new Uint8Array(bytes.length);
    for (let i = 0; i < bytes.length; i++) plain[i] = inv[bytes[i]] ^ Math.floor(xorRng() * 256);
    // Only a technique that gives back "NC:" can be the right one; the rest needn't be decoded
    if (plain[0] !== 0x4e || plain[1] !== 0x43 || plain[2] !== 0x3a) return null;
    const text = fromUtf8(plain);
    return text?.startsWith("NC:") ? text.slice(3) : null;
}

function autoDecrypt(ciphertext) {
    if (!ciphertext.startsWith(MARKER)) return null;
    for (let t = 0; t < 400; t++) {
        const result = decrypt(ciphertext, t);
        if (result !== null) return { text: result, technique: t };
    }
    return null;
}

export default definePlugin({
    name: "EncryptedMessage",
    description: "Encrypts your messages with 400 unique techniques (0–399). Only those who know the key can decrypt.",
    authors: [{ name: "vpg" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Chat"],
    settings: {
        encrypt: { type: "boolean", default: false, description: "Encrypt what I send" },
        technique: { type: "number", default: 0, min: 0, max: 399, description: "Encryption technique (0-399)" },
        decryptIncoming: { type: "boolean", default: true, description: "Show the decrypted text under encrypted messages" }
    },
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, request => {
            const content = request.body?.content;
            if (!ctx.settings.encrypt || typeof content !== "string" || content.trim().length === 0 || content.startsWith(MARKER)) return;
            const technique = Math.max(0, Math.min(399, Math.floor(ctx.settings.technique)));
            const encrypted = encrypt(content, technique);
            if (encrypted.length > 2000) {
                ctx.ui.toast(`Message too long to encrypt (${encrypted.length}/2000)`);
                // Empty content: Discord sends nothing, the way Endcord cancels it
                return { ...request, body: { ...request.body, content: "" } };
            }
            return { ...request, body: { ...request.body, content: encrypted } };
        });
        const received = message => {
            if (!ctx.settings.decryptIncoming || typeof message.content !== "string" || !message.content.startsWith(MARKER)) return;
            const found = autoDecrypt(message.content.split("\n")[0]);
            if (!found) return;
            return { ...message, content: `${message.content}\n${found.text}\n-# (decrypted, technique ${found.technique})` };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", received);
        ctx.gateway.intercept("MESSAGE_UPDATE", received);
    }
});
