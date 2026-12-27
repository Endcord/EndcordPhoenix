export default definePlugin({
    apiVersion: 2,
    name: "UnicodeInspect",
    description: "Copies Unicode code points and encoding sizes, including invisible characters",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "unicodeinspect",
            description: "Inspect Unicode code points in pasted text",
            options: [{ name: "text", description: "Text to inspect", type: "string" }],
            execute: ({ text }) => {
                if (typeof text !== "string" || !text || text.length > 512 || [...text].length > 256) {
                    ctx.ui.toast("Give text containing at most 256 Unicode code points.");
                    return "";
                }
                const points = [...text].map(c => c.codePointAt(0));
                const valid = points.every(n => n < 0xd800 || n > 0xdfff);
                const bytes = points.reduce((size, n) => size + (n <= 0x7f ? 1 : n <= 0x7ff ? 2 : n <= 0xffff ? 3 : 4), 0);
                ctx.ui.copy([
                    `${points.length} code points, ${text.length} UTF-16 units, ${valid ? bytes + " UTF-8 bytes" : "invalid UTF-16"}`,
                    points.map(n => "U+" + n.toString(16).toUpperCase().padStart(4, "0")).join(" ")
                ].join("\n"));
                ctx.ui.toast("Unicode report copied.");
                return "";
            }
        });
    }
});
