function decode(part) {
    return decodeURIComponent(part.replace(/\+/g, " "));
}

export default definePlugin({
    apiVersion: 2,
    name: "QueryInspector",
    description: "Decodes a URL query string into ordered name and value pairs, including repeated names",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "queryinspect",
            description: "Copy query string parameters as JSON pairs",
            options: [{ name: "query", description: "Query string, optionally starting with ?", type: "string" }],
            execute: ({ query }) => {
                try {
                    if (typeof query !== "string" || !query || query.length > 4000 || /[\s#]/.test(query) || /^\w+:\/\//.test(query)) throw new Error();
                    const fields = query.replace(/^\?/, "").split("&").filter(Boolean);
                    if (fields.length > 256) throw new Error();
                    const pairs = fields.map(field => {
                        const at = field.indexOf("=");
                        return at < 0 ? [decode(field), ""] : [decode(field.slice(0, at)), decode(field.slice(at + 1))];
                    });
                    const result = JSON.stringify(pairs);
                    if (result.length > 16000) throw new Error();
                    ctx.ui.copy(result);
                    ctx.ui.toast(`Copied ${pairs.length} query parameters.`);
                } catch {
                    ctx.ui.toast("Give a valid query string of up to 4000 characters.");
                }
                return "";
            }
        });
    }
});
