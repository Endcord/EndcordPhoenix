// Clear URLs: strips tracking junk (utm_*, fbclid, and the like) from links in messages you send, so you don't pass it
// on. It only edits the query of http(s) links; the rest of your message is untouched.

export default definePlugin({
    name: "Clear URLs",
    description: "Removes tracking parameters from links in messages you send.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    settings: {
        params: {
            type: "string",
            default: "utm_*, fbclid, gclid, gclsrc, dclid, msclkid, igshid, igsh, mc_eid, mc_cid, yclid, _openstat, twclid, ttclid, vero_id, wickedid, spm, scm",
            description: "Parameter names to remove, separated by commas. A name ending in * removes any that start with it"
        }
    },
    start(ctx) {
        const clean = content => {
            if (typeof content !== "string" || content.indexOf("?") < 0 || !/https?:\/\//i.test(content)) return content;
            const specs = ctx.settings.params.split(/[\s,]+/).map(part => part.trim().toLowerCase()).filter(Boolean);
            const exact = new Set(specs.filter(spec => !spec.endsWith("*")));
            const prefixes = specs.filter(spec => spec.endsWith("*")).map(spec => spec.slice(0, -1));
            const drop = name => {
                const lower = name.toLowerCase();
                return exact.has(lower) || prefixes.some(prefix => lower.startsWith(prefix));
            };
            return content.replace(/https?:\/\/[^\s<>()]+/gi, url => {
                const q = url.indexOf("?");
                if (q < 0) return url;
                let rest = url.slice(q + 1);
                let hash = "";
                const h = rest.indexOf("#");
                if (h >= 0) {
                    hash = rest.slice(h);
                    rest = rest.slice(0, h);
                }
                const kept = rest.split("&").filter(pair => {
                    if (!pair) return false;
                    const eq = pair.indexOf("=");
                    return !drop(eq < 0 ? pair : pair.slice(0, eq));
                });
                return url.slice(0, q) + (kept.length ? "?" + kept.join("&") : "") + hash;
            });
        };
        const apply = request => {
            const body = request.body;
            if (!body || typeof body.content !== "string") return;
            const cleaned = clean(body.content);
            if (cleaned === body.content) return;
            return { ...request, body: { ...body, content: cleaned } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, apply);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:message" }, apply);
    }
});
