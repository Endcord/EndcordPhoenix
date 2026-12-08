// Translate: Endcord's Translate on Phoenix, through Google Translate as Endcord asks it. With Auto-Translate on, what you
// send goes out translated into your language for sent messages (the send waits for it, up to a couple of seconds; a
// failure sends it as written, with a notification). "Translate last message" translates the last message someone sent
// in the channel you last typed in, into your language for received messages, and shows it in a notification and on the
// clipboard. (Endcord adds a button to each message and to the chat bar; Phoenix draws those itself. DeepL and Kagi need
// an API key or a session sent as a credential, which plugins can't send here, so Google is the one service.)

const GOOGLE_KEY = "google-key-removed-from-history";

const googleUrl = (text, sourceLang, targetLang) =>
    `https://translate-pa.googleapis.com/v1/translate?${new URLSearchParams({
        "params.client": "gtx",
        dataTypes: "TRANSLATION",
        key: GOOGLE_KEY,
        "query.sourceLanguage": sourceLang,
        "query.targetLanguage": targetLang,
        "query.text": text
    })}`;

const language = (value, fallback) => (/^[a-zA-Z]{2,3}(?:-[a-zA-Z0-9]{2,8})?$|^auto$/.test(String(value).trim()) ? String(value).trim() : fallback);

export default definePlugin({
    name: "Translate",
    description: "Translate messages with Google Translate, DeepL or Kagi.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    settings: {
        service: { type: "select", default: "google", description: "Translation provider", options: [{ label: "Google Translate", value: "google" }] },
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
            if (typeof data?.translation !== "string") throw new Error(`Failed to translate "${text}"`);
            return { sourceLanguage: data.sourceLanguage ?? "?", text: data.translation };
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

        // The last message someone else sent, per channel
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
                ctx.ui.toast("No message to translate yet: type in a channel first, then wait for someone to write.");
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
