export default definePlugin({
    apiVersion: 2,
    name: "MarkdownQuote",
    description: "Quotes or removes one level of Markdown blockquotes from pasted text",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        for (const [name, quote] of [["quotelines", true], ["unquotelines", false]]) {
            ctx.commands.register({
                name,
                description: quote ? "Copy text as a Markdown blockquote" : "Remove one level of Markdown blockquotes",
                options: [{ name: "text", description: "Multiline text", type: "string" }],
                execute: ({ text }) => {
                    if (typeof text !== "string" || !text || text.length > 5000) {
                        ctx.ui.toast("Paste text of up to 5000 characters.");
                        return "";
                    }
                    const result = text.split(/\r\n|\n|\r/).map(line => quote ? (line ? "> " + line : ">") : line.replace(/^> ?/, "")).join("\n");
                    ctx.ui.copy(result);
                    ctx.ui.toast("Text copied.");
                    return "";
                }
            });
        }
    }
});
