export default definePlugin({
    apiVersion: 2,
    name: "URLCodec",
    description: "Copies encoded or decoded URL components without opening a link or making a request",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        for (const [name, encode] of [["urlencode", true], ["urldecode", false]]) {
            ctx.commands.register({
                name,
                description: encode ? "Copy a percent-encoded URL component" : "Copy a decoded URL component",
                options: [{ name: "text", description: "URL component text", type: "string" }],
                execute: ({ text }) => {
                    try {
                        if (typeof text !== "string" || !text || text.length > 4000) throw new Error();
                        const result = encode ? encodeURIComponent(text).replace(/[!'()*]/g, c => "%" + c.charCodeAt(0).toString(16).toUpperCase()) : decodeURIComponent(text);
                        if (result.length > 16000 || /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/.test(result)) throw new Error();
                        ctx.ui.copy(result);
                        ctx.ui.toast("URL component copied.");
                    } catch {
                        ctx.ui.toast("Invalid or oversized URL component.");
                    }
                    return "";
                }
            });
        }
    }
});
