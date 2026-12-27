function rgb(value) {
    const hex = /^#?([a-f0-9]{3}|[a-f0-9]{6})$/i.exec(value ?? "")?.[1];
    if (!hex) throw new Error();
    return (hex.length === 3 ? [...hex].map(c => c + c) : hex.match(/../g)).map(c => parseInt(c, 16));
}


function copyPng(ctx, image) {
    const bytes = ctx.media.encodePng(image);
    if (bytes.length > 12000) {
        ctx.ui.toast("The PNG is too large to copy as base64.");
        return;
    }
    ctx.ui.copy("data:image/png;base64," + btoa(Array.from(bytes, b => String.fromCharCode(b)).join("")));
    ctx.ui.toast(`Copied PNG data URI (${image.width}x${image.height}).`);
}

export default definePlugin({
    apiVersion: 2,
    name: "ColorSwatch",
    description: "Generate a local PNG strip of up to eight opaque color swatches",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "colorswatch",
            description: "Generate a local PNG strip of up to eight opaque color swatches",
            options: [{ name: "colors", description: "Space-separated hex colors (1-8)", type: "string" }],
            execute: ({ colors }) => {
                try {
                    const values = (colors ?? "").trim().split(/\s+/);
                    if (values.length > 8) throw new Error();
                    const palette = values.map(rgb);
                    const width = palette.length * 32, height = 32;
                    const rgba = new Uint8Array(width * height * 4);
                    for (let y = 0; y < height; y++) {
                        for (let x = 0; x < width; x++) rgba.set([...palette[Math.floor(x / 32)], 255], 4 * (y * width + x));
                    }
                    copyPng(ctx, { width, height, rgba });
                } catch {
                    ctx.ui.toast("Give one to eight opaque hex colors.");
                }
                return "";
            }
        });
    }
});
