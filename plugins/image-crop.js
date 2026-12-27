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
    name: "ImageCrop",
    description: "Crop a rectangle from a pasted PNG",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "imagecrop",
            description: "Crop a rectangle from a pasted PNG",
            options: [{ name: "rect", description: "x,y,width,height", type: "string" }, { name: "data", description: "PNG base64 or data URI", type: "string" }],
            execute: ({ rect, data }) => {
                try {
                    if (!/^\d{1,3},\d{1,3},\d{1,3},\d{1,3}$/.test(rect)) throw new Error();
                    const [x, y, width, height] = rect.split(",").map(Number);
                    const image = readPng(ctx, data);
                    if (!width || !height || x + width > image.width || y + height > image.height) throw new Error();
                    const rgba = new Uint8Array(width * height * 4);
                    for (let row = 0; row < height; row++) {
                        const offset = 4 * ((y + row) * image.width + x);
                        rgba.set(image.rgba.subarray(offset, offset + width * 4), row * width * 4);
                    }
                    copyPng(ctx, { width, height, rgba });
                } catch {
                    ctx.ui.toast("Use x,y,width,height inside a valid static PNG.");
                }
                return "";
            }
        });
    }
});
