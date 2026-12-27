export default definePlugin({
    apiVersion: 2,
    name: "DecodeBase64",
    description: "/decodebase64 copies the decoded UTF-8 text without sending it to the channel",
    authors: [{ name: "rootpoi" }, { name: "kraethis" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "decodebase64",
            description: "Copy text from a base64 string",
            options: [{ name: "encoded", description: "Base64 text", type: "string" }],
            execute: ({ encoded }) => {
                if (typeof encoded !== "string" || encoded.length > 4000 || !/^[A-Za-z0-9+/]+={0,2}$/.test(encoded)) {
                    ctx.ui.toast("Give a base64 string of up to 4000 characters.");
                    return "";
                }
                try {
                    const bytes = atob(encoded);
                    const canonical = btoa(bytes);
                    if (encoded !== canonical && encoded !== canonical.replace(/=+$/, "")) throw new Error();
                    const decoded = decodeURIComponent(Array.from(bytes, c => `%${c.charCodeAt(0).toString(16).padStart(2, "0")}`).join(""));
                    if (/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/.test(decoded)) throw new Error();
                    ctx.ui.copy(decoded);
                    ctx.ui.toast("Decoded text copied.");
                } catch {
                    ctx.ui.toast("That isn't valid base64-encoded UTF-8 text.");
                }
                return "";
            }
        });
    }
});
