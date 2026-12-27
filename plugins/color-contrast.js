function luminance(text) {
    const hex = /^#?([a-f0-9]{3}|[a-f0-9]{6})$/i.exec(text ?? "")?.[1];
    if (!hex) return null;
    const rgb = hex.length === 3 ? [...hex].map(n => n + n) : hex.match(/../g);
    const linear = rgb.map(n => {
        const s = parseInt(n, 16) / 255;
        return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
    });
    return linear[0] * 0.2126 + linear[1] * 0.7152 + linear[2] * 0.0722;
}

export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "ColorContrast",
    description: "Checks the WCAG contrast ratio of two opaque hex colors locally",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    settings: {
        foreground: { type: "color", default: "#ffffff", description: "Text color", page: "checker" },
        background: { type: "color", default: "#222222", description: "Background color", page: "checker" }
    },
    actions: {
        check: { label: "Check contrast", description: "Show the contrast ratio of the selected colors", page: "checker", saves: true }
    },
    ui: {
        pages: [{
            id: "checker", title: "Contrast checker",
            nodes: [
                { type: "heading", text: "Text readability" },
                { type: "card", title: "Colors", nodes: [
                    { type: "setting", key: "foreground" },
                    { type: "setting", key: "background" },
                    { type: "button", key: "check" }
                ] },
                { type: "notice", text: "AA requires 4.5:1 for normal text or 3:1 for large text. This checks opaque colors only." },
                { type: "code", text: "/contrast #ffffff #222222" }
            ]
        }]
    },
    start(ctx) {
        const report = (foreground, background) => {
            const a = luminance(foreground), b = luminance(background);
            if (a === null || b === null) ctx.ui.toast("Give two opaque 3- or 6-digit hex colors.");
            else {
                const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
                const grade = ratio >= 7 ? "AAA normal text" : ratio >= 4.5 ? "AA normal text" : ratio >= 3 ? "AA large text only" : "Below AA for text";
                ctx.ui.toast(`${ratio.toFixed(2)}:1 - ${grade}`);
            }
        };
        ctx.ui.onAction("check", () => report(ctx.settings.foreground, ctx.settings.background));
        ctx.commands.register({
            name: "contrast",
            description: "Check two colors, e.g. /contrast #fff #222",
            options: [{ name: "foreground", description: "Foreground hex", type: "string" }, { name: "background", description: "Background hex", type: "string" }],
            execute: ({ foreground, background }) => {
                report(foreground, background);
                return "";
            }
        });
    }
});
