export default definePlugin({
    apiVersion: 2,
    name: "EncodeBase64",
    description: "Copies a UTF-8 string as base64",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "encodebase64",
            description: "Copy UTF-8 text encoded as base64",
            options: [{ name: "text", description: "Text to encode", type: "string" }],
            execute: ({ text }) => {
                try {
                    if (typeof text !== "string" || !text || text.length > 2000) throw new Error();
                    const bytes = encodeURIComponent(text).replace(/%([0-9A-F]{2})/g, (_, pair) => String.fromCharCode(parseInt(pair, 16)));
                    ctx.ui.copy(btoa(bytes));
                    ctx.ui.toast("Base64 copied.");
                } catch {
                    ctx.ui.toast("Give valid text of up to 2000 characters.");
                }
                return "";
            }
        });
    }
});
