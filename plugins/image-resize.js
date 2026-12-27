function readPng(ctx, data) {
    if (typeof data !== "string" || data.length > 4000) throw new Error();
    const encoded = data.replace(/^data:image\/png;base64,/, "");
    const binary = atob(encoded);
    const canonical = btoa(binary);
    if (encoded !== canonical && encoded !== canonical.replace(/=+$/, "")) throw new Error();
    return ctx.media.decodePng(Uint8Array.from(binary, c => c.charCodeAt(0)));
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
    name: "ImageResize",
    description: "Resize a pasted PNG using nearest-neighbor sampling",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "imageresize",
            description: "Resize a pasted PNG using nearest-neighbor sampling",
            options: [{ name: "size", description: "Widthxheight (up to 16384 pixels)", type: "string" }, { name: "data", description: "PNG base64 or data URI", type: "string" }],
            execute: ({ size, data }) => {
                try {
                    const match = /^(\d{1,3})x(\d{1,3})$/.exec(size);
                    if (!match) throw new Error();
                    const width = Number(match[1]), height = Number(match[2]);
                    if (!width || !height || width > 512 || height > 512 || width * height > 16384) throw new Error();
                    const image = readPng(ctx, data);
                    const rgba = new Uint8Array(width * height * 4);
                    for (let y = 0; y < height; y++) {
                        for (let x = 0; x < width; x++) {
                            const i = 4 * (Math.floor(y * image.height / height) * image.width + Math.floor(x * image.width / width));
                            rgba.set(image.rgba.subarray(i, i + 4), 4 * (y * width + x));
                        }
                    }
                    copyPng(ctx, { width, height, rgba });
                } catch {
                    ctx.ui.toast("Use WIDTHxHEIGHT (axes 1-512, up to 16384 pixels) and a valid static PNG.");
                }
                return "";
            }
        });
    }
});
