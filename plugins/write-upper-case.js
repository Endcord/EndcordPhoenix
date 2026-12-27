export default definePlugin({
    apiVersion: 2,
    name: "WriteUpperCase",
    description: "Capitalizes the first letter of each sentence you send",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Appearance", "Customization", "Chat"],
    permissions: ["requests"],
    settings: {
        blockedWords: { type: "string", default: "http, https, ok", description: "Words not to capitalize, separated by commas" }
    },
    start(ctx) {
        const handle = request => {
            const content = request.body?.content;
            if (!content) return;
            // empty entries are dropped, an empty word would match every sentence
            const blocked = String(ctx.settings.blockedWords ?? "").split(",").map(word => word.trim()).filter(Boolean);
            const sentences = content.split(/(?<=[.!?]+['")\]]*)(\s+)/);
            const changed = sentences
                .map((element, i) => {
                    if (i % 2 === 1) return element;
                    if (!blocked.some(word => element.toLowerCase().startsWith(word.toLocaleLowerCase()))) return element.charAt(0).toUpperCase() + element.slice(1);
                    return element;
                })
                .join("");
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, handle);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, handle);
    }
});
