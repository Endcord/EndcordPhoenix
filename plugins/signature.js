// Endcord's chat bar toggle has no place in Phoenix's chat box, so the switch is in the settings.

export default definePlugin({
    apiVersion: 2,
    name: "Signature",
    description: "Adds a signature to the end of your messages",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Appearance", "Chat"],
    permissions: ["requests"],
    settings: {
        name: { type: "string", default: "a chronic discord user", description: "Text added under your messages" },
        textHeader: { type: "string", default: ">", description: "Text before the signature" },
        isEnabled: { type: "boolean", default: true, description: "Add the signature" }
    },
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" },  request => {
            const content = request.body?.content;
            // Empty means another plugin held the message back (SecretGuard, EncryptedMessage). A signature alone would
            // send it anyway.
            if (!ctx.settings.isEnabled || typeof content !== "string" || !content.trim()) return;
            const header = ctx.settings.textHeader ? `${ctx.settings.textHeader} ` : "";
            return { ...request, body: { ...request.body, content: `${content}\n${header}${ctx.settings.name}` } };
        });
    }
});
