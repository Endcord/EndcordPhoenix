// Links you send are cleaned by the ClearURLs project's rules, fetched daily and cached for when GitHub is down.
// Received links and their previews use the simpler parameter list in the settings.

const CLEAR_URLS_JSON_URL = "https://raw.githubusercontent.com/ClearURLs/Rules/master/data.min.json";
const REFRESH_AFTER = 24 * 60 * 60 * 1000;

export default definePlugin({
    apiVersion: 2,
    name: "ClearURLs",
    description: "Removes tracking parameters from links you send and receive",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "3.0.0",
    category: "privacy",
    tags: ["Privacy", "Utility"],
    permissions: ["gateway-write", "requests", "net"],
    settings: {
        cleanReceived: { type: "boolean", default: true, description: "Also clean links in messages you receive" },
        params: {
            type: "string",
            default: "utm_*, fbclid, gclid, gclsrc, dclid, msclkid, igshid, igsh, mc_eid, mc_cid, yclid, _openstat, twclid, ttclid, vero_id, wickedid, spm, scm",
            description: "Parameters to remove from received links, separated by commas (a name ending in * matches any that start with it)"
        },
        cleanEmbeds: { type: "boolean", default: true, description: "Also clean links inside the previews of received messages" }
    },
    start(ctx) {
        // ClearURLs' providers, read the way Endcord reads them
        let rules = [];
        const build = data => {
            const out = [];
            for (const [name, provider] of Object.entries(data?.providers ?? {})) {
                // One provider with a pattern JavaScript can't parse mustn't drop the rest
                try {
                    out.push({
                        name,
                        urlPattern: new RegExp(provider.urlPattern, "i"),
                        rules: provider.rules?.map(rule => new RegExp(rule, "i")),
                        rawRules: provider.rawRules?.map(rule => new RegExp(rule, "i")),
                        exceptions: provider.exceptions?.map(rule => new RegExp(rule, "i"))
                    });
                } catch {
                    ctx.log.warn(`Skipping the rules for ${name}`);
                }
            }
            return out;
        };
        const cached = ctx.storage.get("rules");
        if (cached?.data) rules = build(cached.data);
        if (!cached || Date.now() - (cached.at ?? 0) > REFRESH_AFTER) {
            ctx.net
                .fetch(CLEAR_URLS_JSON_URL)
                .then(response => (response.ok ? response.json() : Promise.reject(new Error(`status ${response.status}`))))
                .then(data => {
                    rules = build(data);
                    ctx.storage.set("rules", { at: Date.now(), data });
                })
                .catch(error => ctx.log.warn(`Couldn't fetch the ClearURLs rules, using the cached ones: ${error.message}`));
        }

        const replacer = match => {
            let url;
            try {
                url = new URL(match);
            } catch {
                return match;
            }
            if (url.searchParams.entries().next().done) return match;
            for (const { urlPattern, exceptions, rawRules, rules: params } of rules) {
                if (!urlPattern.test(url.href) || exceptions?.some(ex => ex.test(url.href))) continue;
                const toDelete = [];
                if (params) url.searchParams.forEach((_, param) => {
                    if (params.some(rule => rule.test(param))) toDelete.push(param);
                });
                toDelete.forEach(param => url.searchParams.delete(param));
                let cleaned = url.href;
                rawRules?.forEach(rawRule => {
                    cleaned = cleaned.replace(rawRule, "");
                });
                try {
                    url = new URL(cleaned);
                } catch {
                    return match;
                }
            }
            return url.toString();
        };
        const outgoing = request => {
            const content = request.body?.content;
            if (!content || !/http(s)?:\/\//.test(content) || !rules.length) return;
            const changed = content.replace(/(https?:\/\/[^\s<]+[^<.,:;"'>)|\]\s])/g, replacer);
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, outgoing);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, outgoing);

        // Received messages use the parameter list from the settings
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
            // `si` tracks shares on YouTube and Spotify but can be a real parameter elsewhere
            const host = url.slice(0, q).toLowerCase();
            const extra = host.includes("youtu.be") || host.includes("youtube.com") || host.includes("spotify.com") ? new Set(["si"]) : new Set();
            const kept = rest.split("&").filter(pair => {
                if (!pair) return false;
                const eq = pair.indexOf("=");
                const name = eq < 0 ? pair : pair.slice(0, eq);
                return !extra.has(name.toLowerCase()) && !shouldDrop(name, exact, prefixes);
            });
            return url.slice(0, q) + (kept.length ? `?${kept.join("&")}` : "") + hash;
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
                    out[key] = deep(value[key], depth + 1);
                    if (out[key] !== value[key]) changed = true;
                }
                return changed ? out : value;
            }
            return value;
        };
        const received = message => {
            if (!ctx.settings.cleanReceived || typeof message.content !== "string") return;
            const content = clean(message.content);
            const embeds = ctx.settings.cleanEmbeds && Array.isArray(message.embeds) ? deep(message.embeds, 0) : message.embeds;
            if (content === message.content && embeds === message.embeds) return;
            return { ...message, content, embeds };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", received);
        ctx.gateway.intercept("MESSAGE_UPDATE", received);
    }
});
