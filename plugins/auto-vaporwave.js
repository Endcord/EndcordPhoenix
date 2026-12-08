// AutoVaporwave: Endcord's AutoVaporwave on Phoenix. Every message you send goes out in fullwidth text. (Edits keep
// what you type: Phoenix's edit request isn't reached yet.)

const toFullwidth = text => text.replace(/[ -~]/g, c => (c === " " ? String.fromCharCode(0x3000) : String.fromCharCode(c.charCodeAt(0) + 0xfee0)));

export default definePlugin({
    name: "AutoVaporwave",
    description: "Turn every message you send into fullwidth text automatically.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Fun", "Chat"],
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" },  request => {
            const content = request.body?.content;
            if (!content) return;
            return { ...request, body: { ...request.body, content: toFullwidth(content) } };
        });
    }
});
