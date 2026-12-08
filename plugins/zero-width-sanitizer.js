// ZeroWidthSanitizer: Endcord's ZeroWidthSanitizer on Phoenix. Invisible characters (zero-width spaces and joiners,
// direction marks, soft hyphens, the byte order mark) are taken out of what you send, so text you paste can't carry a
// hidden fingerprint. (Edits aren't reached yet: Phoenix's edit request goes another way.)

// The characters Endcord removes, built from their code points
const RANGES = [[0x200b, 0x200d], [0x200e, 0x200f], [0x202a, 0x202e], [0x2060, 0x2064], [0x206a, 0x206f], [0xfeff, 0xfeff], [0x00ad, 0x00ad]];
const INVISIBLE = new RegExp(`[${RANGES.map(([a, b]) => (a === b ? `\\u${a.toString(16).padStart(4, "0")}` : `\\u${a.toString(16).padStart(4, "0")}-\\u${b.toString(16).padStart(4, "0")}`)).join("")}]`, "g");

// EncryptedMessage's mark (zero-width space, non-joiner, joiner) and the hex and noise after it
const MARKER = String.fromCodePoint(0x200b, 0x200c, 0x200d);
const ENCRYPTED = new RegExp(`^${MARKER}[0-9a-f]{2}`);

export default definePlugin({
    name: "ZeroWidthSanitizer",
    description: "Removes invisible zero-width characters from messages to prevent fingerprinting and tracking",
    authors: [{ name: "rootpoi" }, { name: "kraethis" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Chat", "Utility"],
    settings: {
        sanitizeOutgoing: { type: "boolean", default: true, description: "Sanitize outgoing messages (before sending)" },
        showToastOnDetection: { type: "boolean", default: true, description: "Show a notification when invisible characters are detected" },
        verboseLogs: { type: "boolean", default: false, description: "Show detailed logs in the log" }
    },
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" },  request => {
            const content = request.body?.content;
            if (!ctx.settings.sanitizeOutgoing || typeof content !== "string") return;
            // EncryptedMessage's ciphertext starts with three of these on purpose; that mark stays
            const kept = ENCRYPTED.test(content) ? MARKER : "";
            const rest = content.slice(kept.length);
            INVISIBLE.lastIndex = 0;
            if (!INVISIBLE.test(rest)) return;
            INVISIBLE.lastIndex = 0;
            const changed = kept + rest.replace(INVISIBLE, "");
            if (ctx.settings.verboseLogs) ctx.log.info(`Removed invisible characters from an outgoing message in ${request.path.split("/")[2]}`);
            if (ctx.settings.showToastOnDetection) ctx.ui.toast("ZeroWidthSanitizer: tracking characters removed from your message");
            return { ...request, body: { ...request.body, content: changed } };
        });
    }
});
