export default definePlugin({
    apiVersion: 2,
    name: "LineDedupe",
    description: "Removes duplicate lines while retaining the first occurrence and original order",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "dedupelines",
            description: "Copy unique lines, retaining their original order",
            options: [{ name: "text", description: "Multiline text", type: "string" }],
            execute: ({ text }) => {
                if (typeof text !== "string" || !text || text.length > 12000) {
                    ctx.ui.toast("Paste text of up to 12000 characters.");
                    return "";
                }
                const lines = text.split(/\r\n|\n|\r/);
                const unique = [...new Set(lines)];
                ctx.ui.copy(unique.join("\n"));
                ctx.ui.toast(`Copied ${unique.length} lines, removed ${lines.length - unique.length} duplicates.`);
                return "";
            }
        });
    }
});
