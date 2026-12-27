// the characters Endcord removes
const RANGES = [[0x200b, 0x200d], [0x200e, 0x200f], [0x202a, 0x202e], [0x2060, 0x2064], [0x206a, 0x206f], [0xfeff, 0xfeff], [0x00ad, 0x00ad]];
const INVISIBLE = new RegExp(`[${RANGES.map(([a, b]) => (a === b ? `\\u${a.toString(16).padStart(4, "0")}` : `\\u${a.toString(16).padStart(4, "0")}-\\u${b.toString(16).padStart(4, "0")}`)).join("")}]`, "g");

// the zero-width joiner also builds emoji (families, flags), so it stays between two emoji
const JOINER = String.fromCodePoint(0x200d);
const EMOJI_BEFORE = /\p{Extended_Pictographic}[\u{FE0F}\u{1F3FB}-\u{1F3FF}]?$/u;
const EMOJI_AFTER = /^\p{Extended_Pictographic}/u;
const joinsEmoji = (text, at) => EMOJI_BEFORE.test(text.slice(Math.max(0, at - 4), at)) && EMOJI_AFTER.test(text.slice(at + 1, at + 3));

// EncryptedMessage starts its text with ZWSP, ZWNJ, ZWJ and hex, and that marker has to stay
const MARKER = String.fromCodePoint(0x200b, 0x200c, 0x200d);
const ENCRYPTED = new RegExp(`^${MARKER}[0-9a-f]{2}`);

export default definePlugin({
    apiVersion: 2,
    name: "ZeroWidthSanitizer",
    description: "Removes invisible zero-width characters from messages to prevent fingerprinting and tracking",
    authors: [{ name: "rootpoi" }, { name: "kraethis" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Chat", "Utility"],
    permissions: ["requests", "ui-actions"],
    settings: {
        sanitizeOutgoing: { type: "boolean", default: true, description: "Clean messages you send" },
        sanitizeEdits: { type: "boolean", default: true, description: "Clean messages you edit" },
        showToastOnDetection: { type: "boolean", default: true, description: "Notify when invisible characters are removed" },
        verboseLogs: { type: "boolean", default: false, description: "Log each message that gets cleaned" }
    },
    start(ctx) {
        const handle = (request, edited) => {
            const content = request.body?.content;
            if (typeof content !== "string") return;
            const kept = ENCRYPTED.test(content) ? MARKER : "";
            const rest = content.slice(kept.length);
            INVISIBLE.lastIndex = 0;
            const cleaned = rest.replace(INVISIBLE, (char, at, whole) => (char === JOINER && joinsEmoji(whole, at) ? char : ""));
            if (cleaned === rest) return;
            const changed = kept + cleaned;
            if (ctx.settings.verboseLogs) {
                ctx.log.info(`Removed invisible characters from an ${edited ? "edited" : "outgoing"} message in ${request.path.split("/")[2]}`);
            }
            if (ctx.settings.showToastOnDetection) ctx.ui.toast("Removed invisible characters from your message");
            return { ...request, body: { ...request.body, content: changed } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, request => {
            if (!ctx.settings.sanitizeOutgoing) return;
            return handle(request, false);
        });
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, request => {
            if (!ctx.settings.sanitizeEdits) return;
            return handle(request, true);
        });
    }
});
