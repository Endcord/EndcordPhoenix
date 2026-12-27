export default definePlugin({
    apiVersion: 2,
    name: "LineSort",
    description: "Sorts pasted lines by code unit, keeping duplicates and original spelling",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        for (const [name, descending] of [["sortlines", false], ["sortlinesdesc", true]]) {
            ctx.commands.register({
                name,
                description: descending ? "Copy lines in descending order" : "Copy lines in ascending order",
                options: [{ name: "text", description: "Multiline text", type: "string" }],
                execute: ({ text }) => {
                    if (typeof text !== "string" || !text || text.length > 12000) {
                        ctx.ui.toast("Paste text of up to 12000 characters.");
                        return "";
                    }
                    const lines = text.split(/\r\n|\n|\r/).sort();
                    if (descending) lines.reverse();
                    ctx.ui.copy(lines.join("\n"));
                    ctx.ui.toast("Sorted lines copied.");
                    return "";
                }
            });
        }
    }
});
