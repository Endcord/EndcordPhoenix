// EmbeddedURLs: Endcord's EmbeddedURLs on Phoenix. TikTok, X/Twitter and Instagram links you send become their
// embed-friendly mirrors (tnktok, fxtwitter, kkinstagram), so posts and videos show in Discord. Every such link in the
// message changes, not only a message that is just the link.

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
    name: "EmbeddedURLs",
    description: "Turns plain social links into embeddable URLs so posts and videos are fully viewable in Discord instead of forcing users to open the external site.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" },  request => {
            const content = request.body?.content;
            if (!content || !/https:\/\//.test(content)) return;
            const changed = content.replace(/https:\/\/[^\s<>]+/g, replaceUrl);
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        });
    }
});
