export default definePlugin({
    apiVersion: 2,
    name: "JSONKeys",
    description: "Copies the top-level keys of a JSON object as a JSON array",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "jsonkeys",
            description: "Copy top-level JSON object keys",
            options: [{ name: "json", description: "JSON object", type: "string" }],
            execute: ({ json }) => {
                try {
                    if (typeof json !== "string" || !json || json.length > 4000) throw new Error();
                    const value = JSON.parse(json);
                    if (value === null || typeof value !== "object" || Array.isArray(value)) throw new Error();
                    const keys = Object.keys(value);
                    if (keys.length > 500) throw new Error();
                    ctx.ui.copy(JSON.stringify(keys));
                    ctx.ui.toast(`Copied ${keys.length} keys.`);
                } catch {
                    ctx.ui.toast("Give a valid JSON object of up to 4000 characters and 500 keys.");
                }
                return "";
            }
        });
    }
});
