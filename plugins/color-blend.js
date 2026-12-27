function rgb(value) {
    const hex = /^#?([a-f0-9]{3}|[a-f0-9]{6})$/i.exec(value ?? "")?.[1];
    if (!hex) throw new Error();
    return (hex.length === 3 ? [...hex].map(c => c + c) : hex.match(/../g)).map(c => parseInt(c, 16));
}

function hex(rgb) {
    return "#" + rgb.map(c => c.toString(16).padStart(2, "0")).join("");
}

export default definePlugin({
    apiVersion: 2,
    name: "ColorBlend",
    description: "Mix two opaque colors by a percentage in sRGB",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "colorblend",
            description: "Mix two opaque colors by a percentage in sRGB",
            options: [{ name: "first", description: "First hex color", type: "string" }, { name: "second", description: "Second hex color", type: "string" }, { name: "percent", description: "Second color percentage (0-100)", type: "string" }],
            execute: ({ first, second, percent }) => {
                try {
                    if (!/^\d{1,3}$/.test(percent) || Number(percent) > 100) throw new Error();
                    const weight = Number(percent) / 100;
                    const a = rgb(first), b = rgb(second);
                    const result = hex(a.map((c, i) => Math.round(c * (1 - weight) + b[i] * weight)));
                    ctx.ui.copy(result);
                    ctx.ui.toast(`Mixed color: ${result} copied.`);
                } catch {
                    ctx.ui.toast("Give two hex colors and a percentage from 0 to 100.");
                }
                return "";
            }
        });
    }
});
