function encode(text) {
    const bytes = encodeURIComponent(text).replace(/%([0-9A-F]{2})/g, (_, pair) => String.fromCharCode(parseInt(pair, 16)));
    return Array.from(bytes, c => c.charCodeAt(0).toString(16).padStart(2, "0")).join("");
}

function decode(text) {
    const hex = text.replace(/\s/g, "");
    if (!/^(?:[0-9a-f]{2})+$/i.test(hex)) throw new Error();
    const decoded = decodeURIComponent(hex.replace(/../g, pair => "%" + pair));
    if (/[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/.test(decoded)) throw new Error();
    return decoded;
}

export default definePlugin({
    apiVersion: 2,
    name: "HexCodec",
    description: "Encodes UTF-8 to hexadecimal and decodes hexadecimal back to text",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        for (const [name, transform, limit] of [["hexencode", encode, 2000], ["hexdecode", decode, 12000]]) {
            ctx.commands.register({
                name,
                description: name === "hexencode" ? "Copy hexadecimal bytes from text" : "Copy UTF-8 text from hexadecimal bytes",
                options: [{ name: "text", description: "Text or hex bytes", type: "string" }],
                execute: ({ text }) => {
                    try {
                        if (typeof text !== "string" || !text || text.length > limit) throw new Error();
                        ctx.ui.copy(transform(text));
                        ctx.ui.toast("Result copied.");
                    } catch {
                        ctx.ui.toast("Invalid or oversized input.");
                    }
                    return "";
                }
            });
        }
    }
});
