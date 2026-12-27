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
    name: "ColorConvert",
    description: "Convert hex or RGB colors to hex, RGB and HSL",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "colorconvert",
            description: "Convert hex or RGB colors to hex, RGB and HSL",
            options: [{ name: "color", description: "Hex or r,g,b", type: "string" }],
            execute: ({ color }) => {
                try {
                    const parts = /^\d{1,3},\d{1,3},\d{1,3}$/.test(color) ? color.split(",").map(Number) : rgb(color);
                    if (parts.some(c => c > 255)) throw new Error();
                    const [r, g, b] = parts.map(c => c / 255);
                    const max = Math.max(r, g, b), min = Math.min(r, g, b);
                    const l = (max + min) / 2, delta = max - min;
                    let h = 0, s = 0;
                    if (delta) {
                        s = delta / (1 - Math.abs(2 * l - 1));
                        h = max === r ? (g - b) / delta : max === g ? 2 + (b - r) / delta : 4 + (r - g) / delta;
                        h = (h * 60 + 360) % 360;
                    }
                    const text = `${hex(parts)} | rgb(${parts.join(", ")}) | hsl(${Math.round(h) % 360}, ${Math.round(s * 100)}%, ${Math.round(l * 100)}%)`;
                    ctx.ui.copy(text);
                    ctx.ui.toast(text);
                } catch {
                    ctx.ui.toast("Give a 3- or 6-digit hex color or r,g,b (0-255).");
                }
                return "";
            }
        });
    }
});
