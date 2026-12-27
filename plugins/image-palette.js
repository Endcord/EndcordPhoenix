function readPng(ctx, data) {
    if (typeof data !== "string" || data.length > 4000) throw new Error();
    const encoded = data.replace(/^data:image\/png;base64,/, "");
    const binary = atob(encoded);
    const canonical = btoa(binary);
    if (encoded !== canonical && encoded !== canonical.replace(/=+$/, "")) throw new Error();
    return ctx.media.decodePng(Uint8Array.from(binary, c => c.charCodeAt(0)));
}

export default definePlugin({
    apiVersion: 2,
    name: "ImagePalette",
    description: "Extract up to eight frequent nontransparent colors from a PNG",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "imagepalette",
            description: "Extract up to eight frequent nontransparent colors from a PNG",
            options: [{ name: "data", description: "PNG base64 or data URI", type: "string" }],
            execute: ({ data }) => {
                try {
                    const image = readPng(ctx, data);
                    if (image.width * image.height > 16384) throw new Error();
                    const counts = new Map();
                    for (let i = 0; i < image.rgba.length; i += 4) {
                        if (image.rgba[i + 3] === 0) continue;
                        const rgb = (image.rgba[i] << 16) | (image.rgba[i + 1] << 8) | image.rgba[i + 2];
                        counts.set(rgb, (counts.get(rgb) || 0) + 1);
                    }
                    if (!counts.size) {
                        ctx.ui.toast("The image is fully transparent.");
                        return "";
                    }
                    const colors = [...counts].sort((a, b) => b[1] - a[1] || a[0] - b[0]).slice(0, 8)
                        .map(([rgb, count]) => `#${rgb.toString(16).padStart(6, "0")} (${count})`);
                    ctx.ui.copy(colors.map(c => c.split(" ")[0]).join(" "));
                    ctx.ui.toast("Frequent RGB colors (pixel counts): " + colors.join(", "));
                } catch {
                    ctx.ui.toast("Give a valid static PNG up to 16384 pixels.");
                }
                return "";
            }
        });
    }
});
