function format(text, compact) {
    JSON.parse(text);
    const tokens = text.match(/"(?:[^"\\]|\\.)*"|[{}\[\],:]|[^\s{}\[\],:"]+/g);
    const output = [];
    let depth = 0;
    const line = () => output.push("\n", "  ".repeat(depth));
    for (let i = 0; i < tokens.length; i++) {
        const token = tokens[i];
        if (token === "{" || token === "[") {
            if (++depth > 64) throw new Error();
            output.push(token);
            if (!compact && tokens[i + 1] !== (token === "{" ? "}" : "]")) line();
        } else if (token === "}" || token === "]") {
            depth--;
            if (!compact && tokens[i - 1] !== (token === "}" ? "{" : "[")) line();
            output.push(token);
        } else {
            output.push(token);
            if (!compact && token === ",") line();
            if (!compact && token === ":") output.push(" ");
        }
    }
    const result = output.join("");
    if (result.length > 16000) throw new Error();
    return result;
}

export default definePlugin({
    apiVersion: 2,
    name: "JSONFormat",
    description: "Formats or minifies pasted JSON without changing its number or string literals",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        for (const [name, compact] of [["jsonformat", false], ["jsonminify", true]]) {
            ctx.commands.register({
                name,
                description: compact ? "Copy minified JSON" : "Copy indented JSON",
                options: [{ name: "json", description: "JSON text", type: "string" }],
                execute: ({ json }) => {
                    try {
                        if (typeof json !== "string" || !json || json.length > 4000) throw new Error();
                        ctx.ui.copy(format(json, compact));
                        ctx.ui.toast("JSON copied.");
                    } catch {
                        ctx.ui.toast("Invalid JSON or formatting limit exceeded.");
                    }
                    return "";
                }
            });
        }
    }
});
