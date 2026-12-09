// SecretGuard: Endcord's SecretGuard on Phoenix. A message that looks like it has a token, a key, a password or a card
// number in it isn't sent: what Discord receives is the message without its text, which it refuses, so nothing leaves
// your computer and Phoenix shows the message as not sent. Send it again within a minute (Phoenix's retry, or the same
// text again) and it goes as written.

function luhn(digits) {
    let sum = 0;
    for (let i = 0; i < digits.length; i++) {
        let d = digits.charCodeAt(digits.length - 1 - i) - 48;
        if (i % 2 === 1 && (d *= 2) > 9) d -= 9;
        sum += d;
    }
    return sum % 10 === 0;
}

const pattern = re => text => re.test(text);
// şifre and пароль, written from their code points
const PASSWORD_WORDS = ["password", "passwd", "pwd", `${String.fromCharCode(0x15f)}ifre`, "parola", `contrase${String.fromCharCode(0xf1)}a`, "mot de passe", String.fromCharCode(0x43f, 0x430, 0x440, 0x43e, 0x43b, 0x44c)];
const LETTER_BEFORE = new RegExp(`(?<![\\w${String.fromCharCode(0xc0)}-${String.fromCharCode(0x24f)}${String.fromCharCode(0x400)}-${String.fromCharCode(0x4ff)}])`);
const PASSWORD = new RegExp(`${LETTER_BEFORE.source}(?:${PASSWORD_WORDS.join("|")})\\s*[:=]\\s*\\S{4,}`, "i");

export default definePlugin({
    name: "SecretGuard",
    description: "Stops a message that looks like it has a token, key, password or card number in it. Send it again to send it anyway.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Chat"],
    settings: {
        cards: { type: "boolean", default: true, description: "Also stop messages with a card number in them" },
        passwords: { type: "boolean", default: true, description: "Also stop messages that write out a password, like \"password: hunter2\"" }
    },
    start(ctx) {
        const SECRETS = [
            // A Discord token is the account's id in base64, a timestamp and a signature, joined by dots (an account from
            // before late 2015 has a 17-digit id: 23 characters in base64)
            { name: "a Discord token", test: pattern(/\b[MNO][\w-]{22,27}\.[\w-]{6}\.[\w-]{27,40}\b|\bmfa\.[\w-]{80,}/) },
            { name: "a webhook link", test: pattern(/discord(?:app)?\.com\/api\/(?:v\d+\/)?webhooks\/\d+\/[\w-]{50,}/i) },
            { name: "a private key", test: pattern(/-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----/) },
            { name: "a GitHub token", test: pattern(/\b(?:gh[pousr]_[A-Za-z\d]{36,}|github_pat_\w{60,})\b/) },
            { name: "an API key", test: pattern(/\b(?:sk-(?:ant-|proj-)?[\w-]{32,}|sk_live_[A-Za-z\d]{24,}|AKIA[A-Z\d]{16}|AIza[\w-]{35}|xox[abprs]-[A-Za-z\d-]{20,})\b/) },
            { name: "a login token", test: pattern(/\beyJ[\w-]{10,}\.eyJ[\w-]{10,}\.[\w-]{20,}/) },
            {
                name: "a card number",
                // Only the lengths and first digits cards have: Discord's ids are 17 to 19 digits, so they never match
                test: text =>
                    ctx.settings.cards &&
                    [...text.matchAll(/(?<![\d.,])(?:\d[ -]?){14,15}\d(?![\d.,])/g)].some(m => {
                        const digits = m[0].replace(/\D/g, "");
                        const looksLikeCard = digits.length === 16 ? /^(?:4|5[1-5]|2[2-7]|6)/.test(digits) : /^3[47]/.test(digits);
                        return looksLikeCard && luhn(digits);
                    })
            },
            { name: "a password", test: text => ctx.settings.passwords && PASSWORD.test(text) }
        ];
        let stopped = null;
        const SECOND_PRESS_MS = 60000;

        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" },  request => {
            const content = request.body?.content;
            if (!content) return;
            const found = SECRETS.find(secret => secret.test(content));
            if (!found) return;
            const channelId = request.path.split("/")[2];
            if (stopped && stopped.channelId === channelId && stopped.content === content && Date.now() - stopped.at < SECOND_PRESS_MS) {
                stopped = null;
                return;
            }
            stopped = { channelId, content, at: Date.now() };
            // Files go with a message whatever its text: only the text is held back then
            const files = Array.isArray(request.body?.attachments) && request.body.attachments.length > 0;
            ctx.ui.toast(files
                ? `This message looks like it has ${found.name} in it, so its text wasn't sent (its files were). Send it again to send the text anyway.`
                : `This message looks like it has ${found.name} in it, so it wasn't sent. Send it again to send it anyway.`);
            return { ...request, body: { ...request.body, content: "" } };
        });
    },
    stop() {}
});
