// Signature: Endcord's Signature on Phoenix. Your signature goes under every message you send, after the header you
// pick. "Toggle functionality" turns it off without turning the plugin off. (Endcord's chat bar button and menu entry
// have no place in Phoenix's own chat box.)

export default definePlugin({
    name: "Signature",
    description: "Automated fingerprint/end text",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Appearance", "Chat"],
    settings: {
        name: { type: "string", default: "a chronic discord user", description: "The signature that will be added to the end of your messages" },
        textHeader: { type: "string", default: ">", description: "What header to preface text with" },
        isEnabled: { type: "boolean", default: true, description: "Toggle functionality" }
    },
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" },  request => {
            const content = request.body?.content;
            // Empty means another plugin stopped the message (SecretGuard, a message too long to encrypt): a signature
            // alone would send it after all
            if (!ctx.settings.isEnabled || typeof content !== "string" || !content.trim()) return;
            const header = ctx.settings.textHeader ? `${ctx.settings.textHeader} ` : "";
            return { ...request, body: { ...request.body, content: `${content}\n${header}${ctx.settings.name}` } };
        });
    }
});
