// NormalizeMessageLinks: Endcord's NormalizeMessageLinks on Phoenix. Message links you send that point at canary. or
// ptb.discord.com point at discord.com instead. (Endcord changes the link "Copy Message Link" makes; Phoenix copies
// its own, so here the links are changed as they are sent.)

const normalizeHost = host => host.replace(/(^|\b)(canary\.|ptb\.)(discord.com)$/, "$1$3");

export default definePlugin({
    name: "NormalizeMessageLinks",
    description: "Strip canary/ptb from message links",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat"],
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" },  request => {
            const content = request.body?.content;
            if (!content?.includes("discord.com/channels/")) return;
            const changed = content.replace(/https:\/\/([\w.]+)(\/channels\/[\d@me]+\/\d+(?:\/\d+)?)/g, (_, host, path) => `https://${normalizeHost(host)}${path}`);
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        });
    }
});
