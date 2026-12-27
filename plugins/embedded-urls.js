// Every matching link in the message is rewritten, not only a message that is just the link.

const URL_MAP = new Map([
    ["https://www.tiktok.com", "https://www.tnktok.com"],
    ["https://vt.tiktok.com", "https://www.tnktok.com"],
    ["https://x.com", "https://www.fxtwitter.com"],
    ["https://www.twitter.com", "https://www.fxtwitter.com"],
    ["https://www.instagram.com", "https://www.kkinstagram.com"]
]);

function replaceUrl(original) {
    let url;
    try {
        url = new URL(original);
    } catch {
        return original;
    }
    return URL_MAP.has(url.origin) ? URL_MAP.get(url.origin) + url.pathname + url.search : original;
}

export default definePlugin({
    apiVersion: 2,
    name: "EmbeddedURLs",
    description: "Rewrites TikTok, X and Instagram links you send so their posts and videos embed in Discord",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    permissions: ["requests"],
    start(ctx) {
        const handle = request => {
            const content = request.body?.content;
            if (!content || !/https:\/\//.test(content)) return;
            const changed = content.replace(/https:\/\/[^\s<>]+/g, replaceUrl);
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, handle);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, handle);
    }
});
