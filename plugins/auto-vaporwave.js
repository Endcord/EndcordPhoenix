const toFullwidth = text => text.replace(/[ -~]/g, c => (c === " " ? String.fromCharCode(0x3000) : String.fromCharCode(c.charCodeAt(0) + 0xfee0)));

export default definePlugin({
    apiVersion: 2,
    name: "AutoVaporwave",
    description: "Turn every message you send into fullwidth text",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Fun", "Chat"],
    permissions: ["requests"],
    start(ctx) {
        const handle = request => {
            const content = request.body?.content;
            if (!content) return;
            return { ...request, body: { ...request.body, content: toFullwidth(content) } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, handle);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, handle);
    }
});
