// Endcord edits the rules in a table. Here a rule is "find => replace" or "find => replace => only if includes", one
// per line or split by " ;; ". A JSON rule list copied from Endcord's settings works too.

const RULES_CHANNEL_ID = "1102784112584040479";

function stringToRegex(str) {
    const match = str.match(/^(\/)?(.+?)(?:\/([gimsuyv]*))?$/);
    return match
        ? new RegExp(
              match[2],
              match[3]
                  ?.split("")
                  .filter((char, pos, flagArr) => flagArr.indexOf(char) === pos)
                  .join("") ?? "g"
          )
        : new RegExp(str);
}

// "find => replace => only if" lines, or Endcord's [{ find, replace, onlyIfIncludes }]
function readRules(text) {
    const source = String(text ?? "").trim();
    if (!source) return [];
    if (source.startsWith("[")) {
        try {
            const parsed = JSON.parse(source);
            if (Array.isArray(parsed)) return parsed.filter(rule => rule && typeof rule.find === "string").map(rule => ({ find: rule.find, replace: String(rule.replace ?? ""), onlyIfIncludes: String(rule.onlyIfIncludes ?? "") }));
        } catch {}
    }
    return source
        .split(/\r?\n| ;; /)
        .map(line => line.split(" => "))
        .filter(parts => parts.length >= 2 && parts[0])
        .map(([find, replace, onlyIfIncludes = ""]) => ({ find, replace, onlyIfIncludes }));
}

export default definePlugin({
    apiVersion: 2,
    name: "TextReplace",
    description: "Replace text in your messages. Pre-made rules are in #textreplace-rules on Endcord's server.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Customization", "Utility"],
    permissions: ["requests"],
    settings: {
        stringRules: { type: "string", default: "", description: "Simple replacements: find => replace (=> only if includes), split by ' ;; '" },
        regexRules: { type: "string", default: "", description: "Regex replacements: /pattern/flags => replace (=> only if includes), split by ' ;; '" }
    },
    start(ctx) {
        const applyRules = content => {
            if (content.length === 0) return content;
            for (const rule of readRules(ctx.settings.stringRules)) {
                if (rule.onlyIfIncludes && !content.includes(rule.onlyIfIncludes)) continue;
                content = ` ${content} `.replaceAll(rule.find, rule.replace.replaceAll("\\n", "\n")).replace(/^\s|\s$/g, "");
            }
            for (const rule of readRules(ctx.settings.regexRules)) {
                if (rule.onlyIfIncludes && !content.includes(rule.onlyIfIncludes)) continue;
                try {
                    content = content.replace(stringToRegex(rule.find), rule.replace.replaceAll("\\n", "\n"));
                } catch {
                    ctx.log.error(`Invalid regex: ${rule.find}`);
                }
            }
            return content.trim();
        };
        const handle = request => {
            const content = request.body?.content;
            if (typeof content !== "string" || request.path.startsWith(`/channels/${RULES_CHANNEL_ID}/messages`)) return;
            const changed = applyRules(content);
            if (changed !== content && changed.length) return { ...request, body: { ...request.body, content: changed } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, handle);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, handle);
    }
});
