export default definePlugin({
    apiVersion: 2,
    name: "MarkdownEscape",
    description: "Copies text with Markdown formatting punctuation escaped, without sending it",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "markdownescape",
            description: "Escape Markdown punctuation (does not prevent pings)",
            options: [{ name: "text", description: "Text to escape", type: "string" }],
            execute: ({ text }) => {
                if (typeof text !== "string" || !text || text.length > 4000) ctx.ui.toast("Give text of up to 4000 characters.");
                else {
                    ctx.ui.copy(text.replace(/[\\`*_~|>#\[\]()!+.-]/g, c => "\\" + c));
                    ctx.ui.toast("Escaped text copied. This is not a mention blocker.");
                }
                return "";
            }
        });
    }
});
