// Google only, through its keyless web endpoint. DeepL and Kagi need an API key or session sent as a credential,
// which plugins can't send. Endcord's buttons on messages and the chat bar have no place in Phoenix, so "Translate
// last message" is an action instead.

const googleUrl = (text, sourceLang, targetLang) =>
    `https://translate.googleapis.com/translate_a/single?${new URLSearchParams({
        client: "gtx",
        sl: sourceLang,
        tl: targetLang,
        dt: "t",
        q: text
    })}`;

const language = (value, fallback) => (/^[a-zA-Z]{2,3}(?:-[a-zA-Z0-9]{2,8})?$|^auto$/.test(String(value).trim()) ? String(value).trim() : fallback);

export default definePlugin({
    apiVersion: 2,
    name: "Translate",
    description: "Translate messages with Google Translate",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    permissions: ["gateway-read", "requests", "net", "clipboard", "ui-actions"],
    settings: {
        receivedInput: { type: "string", default: "auto", description: "Language incoming messages are translated from" },
        receivedOutput: { type: "string", default: "en", description: "Language incoming messages are translated to" },
        sentInput: { type: "string", default: "auto", description: "Language your messages are translated from" },
        sentOutput: { type: "string", default: "en", description: "Language your messages are translated to" },
        autoTranslate: { type: "boolean", default: false, description: "Automatically translate your messages before sending" }
    },
    actions: {
        last: { label: "Translate last message", description: "Translate the last message in the channel you last typed in" }
    },
    start(ctx) {
        const languages = kind => [language(ctx.settings[`${kind}Input`], "auto"), language(ctx.settings[`${kind}Output`], "en")];
        const read = (data, text) => {
            const parts = Array.isArray(data?.[0]) ? data[0] : [];
            const translated = parts.map(part => (Array.isArray(part) && typeof part[0] === "string" ? part[0] : "")).join("");
            if (!translated) throw new Error(`Failed to translate "${text}"`);
            return { sourceLanguage: typeof data?.[2] === "string" ? data[2] : "?", text: translated };
        };

        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages", slow: true }, request => {
            const content = request.body?.content;
            if (!ctx.settings.autoTranslate || typeof content !== "string" || !content.trim()) return;
            const [from, to] = languages("sent");
            try {
                const response = ctx.net.fetchSync(googleUrl(content, from, to));
                if (!response.ok) throw new Error(`Failed to translate "${content}" (${from} -> ${to})\n${response.status}`);
                const translated = read(response.json(), content).text;
                return translated && translated !== content ? { ...request, body: { ...request.body, content: translated } } : undefined;
            } catch (error) {
                ctx.ui.toast("Couldn't translate your message, so it went as written.");
                ctx.log.warn(String(error?.message ?? error));
            }
        });

        // channel -> last message someone else sent
        const last = new Map();
        const remember = message => {
            if (!message?.channel_id || message.author?.id === ctx.discord.me()?.id) return;
            const content = message.content || message.message_snapshots?.[0]?.message?.content || "";
            if (content) last.set(String(message.channel_id), content);
        };
        ctx.gateway.on("MESSAGE_CREATE", remember);
        ctx.gateway.on("MESSAGE_UPDATE", remember);

        ctx.ui.onAction("last", () => {
            const channel = ctx.discord.currentChannel();
            const content = channel && last.get(channel);
            if (!content) {
                ctx.ui.toast("No message to translate yet. Type in a channel first, then wait for someone to write.");
                return;
            }
            const [from, to] = languages("received");
            ctx.net
                .fetch(googleUrl(content, from, to))
                .then(response => (response.ok ? response.json() : Promise.reject(new Error(`status ${response.status}`))))
                .then(data => {
                    const result = read(data, content);
                    ctx.ui.copy(result.text);
                    ctx.ui.toast(`Translated from ${result.sourceLanguage}: ${result.text}`);
                })
                .catch(error => ctx.ui.toast(`Couldn't translate it: ${error.message}`));
        });
    }
});
