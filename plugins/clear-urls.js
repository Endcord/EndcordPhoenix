// Clear URLs: strips tracking parameters from links in the messages you see, so a copied link stays the link and not the
// campaign that delivered it. It changes the local copy only; the message on Discord's side is untouched.

export default definePlugin({
    name: "Clear URLs",
    description: "Removes tracking parameters from links in messages you see, including link previews.",
    authors: [{ name: "Endcord" }],
    version: "2.0.0",
    category: "privacy",
    tags: ["popular"],
    settings: {
        params: {
            type: "string",
            default: "utm_*, fbclid, gclid, gclsrc, dclid, msclkid, igshid, igsh, mc_eid, mc_cid, yclid, _openstat, twclid, ttclid, vero_id, wickedid, spm, scm",
            description: "Parameter names to remove, separated by commas. A name ending in * removes any that start with it"
        },
        cleanEmbeds: { type: "boolean", default: true, description: "Also clean the URLs inside link previews" }
    },
    start(ctx) {
        const specs = () => ctx.settings.params.split(/[\s,]+/).map(part => part.trim().toLowerCase()).filter(Boolean);
        const shouldDrop = (name, exact, prefixes) => {
            const lower = name.toLowerCase();
            return exact.has(lower) || prefixes.some(prefix => lower.startsWith(prefix));
        };
        const cleanOne = (url, exact, prefixes) => {
            const q = url.indexOf("?");
            if (q < 0) return url;
            let rest = url.slice(q + 1);
            let hash = "";
            const h = rest.indexOf("#");
            if (h >= 0) {
                hash = rest.slice(h);
                rest = rest.slice(0, h);
            }
            // Some sites use `si` as a share id; it is not a tracker everywhere, so only drop it where it is one.
            const host = url.slice(0, q).toLowerCase();
            const extra = host.includes("youtu.be") || host.includes("youtube.com") || host.includes("spotify.com") ? new Set(["si"]) : new Set();
            const kept = rest.split("&").filter(pair => {
                if (!pair) return false;
                const eq = pair.indexOf("=");
                const name = eq < 0 ? pair : pair.slice(0, eq);
                return !extra.has(name.toLowerCase()) && !shouldDrop(name, exact, prefixes);
            });
            const query = kept.length ? "?" + kept.join("&") : "";
            return url.slice(0, q) + query + hash;
        };
        const clean = text => {
            if (typeof text !== "string" || text.indexOf("?") < 0 || !/https?:\/\//i.test(text)) return text;
            const parts = specs();
            const exact = new Set(parts.filter(part => !part.endsWith("*")));
            const prefixes = parts.filter(part => part.endsWith("*")).map(part => part.slice(0, -1));
            return text.replace(/https?:\/\/[^\s<>()]+/gi, url => cleanOne(url, exact, prefixes));
        };
        const deep = (value, depth) => {
            if (depth > 4 || value === null || value === undefined) return value;
            if (typeof value === "string") return /^https?:\/\//i.test(value) ? clean(value) : value;
            if (Array.isArray(value)) {
                let changed = false;
                const out = value.map(item => {
                    const next = deep(item, depth + 1);
                    if (next !== item) changed = true;
                    return next;
                });
                return changed ? out : value;
            }
            if (typeof value === "object") {
                let changed = false;
                const out = {};
                for (const key of Object.keys(value)) {
                    const next = deep(value[key], depth + 1);
                    out[key] = next;
                    if (next !== value[key]) changed = true;
                }
                return changed ? out : value;
            }
            return value;
        };
        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            if (typeof message.content !== "string") return;
            const content = clean(message.content);
            const embeds = ctx.settings.cleanEmbeds && Array.isArray(message.embeds) ? deep(message.embeds, 0) : message.embeds;
            if (content === message.content && embeds === message.embeds) return;
            return { ...message, content, embeds };
        });
        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            if (typeof message.content !== "string") return;
            const content = clean(message.content);
            if (content === message.content) return;
            return { ...message, content };
        });
    }
});
