// Endcord changes the link "Copy Message Link" makes. Phoenix copies its own, so links are fixed as they're sent.

const normalizeHost = host => host.replace(/(^|\b)(canary\.|ptb\.)(discord.com)$/, "$1$3");

export default definePlugin({
    apiVersion: 2,
    name: "NormalizeMessageLinks",
    description: "Strip canary/ptb from message links",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat"],
    permissions: ["requests"],
    start(ctx) {
        const handle = request => {
            const content = request.body?.content;
            if (!content?.includes("discord.com/channels/")) return;
            const changed = content.replace(/https:\/\/([\w.]+)(\/channels\/[\d@me]+\/\d+(?:\/\d+)?)/g, (_, host, path) => `https://${normalizeHost(host)}${path}`);
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, handle);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, handle);
    }
});
