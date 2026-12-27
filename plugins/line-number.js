export default definePlugin({
    apiVersion: 2,
    name: "LineNumber",
    description: "Adds aligned line numbers to pasted text for easier reference",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "numberlines",
            description: "Copy text with aligned line numbers",
            options: [{ name: "text", description: "Multiline text", type: "string" }],
            execute: ({ text }) => {
                if (typeof text !== "string" || !text || text.length > 8000) {
                    ctx.ui.toast("Paste text of up to 8000 characters.");
                    return "";
                }
                const lines = text.split(/\r\n|\n|\r/);
                if (lines.length > 1000) {
                    ctx.ui.toast("Use up to 1000 lines.");
                    return "";
                }
                const width = String(lines.length).length;
                ctx.ui.copy(lines.map((line, i) => String(i + 1).padStart(width) + " | " + line).join("\n"));
                ctx.ui.toast("Numbered lines copied.");
                return "";
            }
        });
    }
});
