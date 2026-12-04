// Secret Guard: a token, a private key, or a card number pasted into chat is a problem even if the message is deleted. This
// redacts the common shapes in the local copy and keeps a count, never the secret itself.

export default definePlugin({
    name: "Secret Guard",
    description: "Redacts tokens, private keys, and card numbers pasted into messages before they are shown.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "privacy",
    tags: [],
    warning: "Redaction is a safety net, not a guarantee. Treat anything pasted into chat as already exposed.",
    settings: {
        tokens: { type: "boolean", default: true, description: "Redact Discord-style tokens and long API keys" },
        privateKeys: { type: "boolean", default: true, description: "Redact PEM private keys" },
        cards: { type: "boolean", default: true, description: "Redact 13–19 digit card-like numbers" },
        notify: { type: "boolean", default: true, description: "Note when something was redacted" }
    },
    start(ctx) {
        const rules = [];
        if (ctx.settings.tokens) {
            rules.push({ name: "token", pattern: /\b[\w-]{20,}\.[\w-]{6,}\.[\w-]{20,}\b/g });
            rules.push({ name: "api key", pattern: /\b(?:sk|pk|rk|ghp|gho|ghs|github_pat|xox[baprs])[-_][A-Za-z0-9_-]{16,}\b/g });
        }
        if (ctx.settings.privateKeys) rules.push({ name: "private key", pattern: /-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z ]*PRIVATE KEY-----/g });
        if (ctx.settings.cards) rules.push({ name: "card number", pattern: /\b(?:\d[ -]?){13,19}\b/g });
        const redact = text => {
            if (typeof text !== "string" || !text) return { text, hits: [] };
            let out = text;
            const hits = [];
            for (const rule of rules) {
                out = out.replace(rule.pattern, () => {
                    hits.push(rule.name);
                    return `[redacted ${rule.name}]`;
                });
            }
            return { text: out, hits };
        };
        const filter = message => {
            const result = redact(message.content);
            if (!result.hits.length) return;
            if (ctx.settings.notify) {
                ctx.ui.toast(`Redacted ${result.hits.length} possible secret${result.hits.length === 1 ? "" : "s"} from ${message.author?.username ?? "a message"}`);
                const list = ctx.storage.get("redactions") ?? [];
                list.push({ channelId: message.channel_id, author: message.author?.username ?? null, kinds: result.hits, at: new Date().toISOString() });
                ctx.storage.set("redactions", list.slice(-200));
            }
            return { ...message, content: result.text };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", filter);
        ctx.gateway.intercept("MESSAGE_UPDATE", filter);
    }
});
