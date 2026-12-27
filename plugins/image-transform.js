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
    name: "ImageTransform",
    description: "Mirror or rotate a pasted PNG without resampling",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "imagetransform",
            description: "Mirror or rotate a pasted PNG without resampling",
            options: [{ name: "mode", description: "flip-x, flip-y, cw, ccw, or 180", type: "string" }, { name: "data", description: "PNG base64 or data URI", type: "string" }],
            execute: ({ mode, data }) => {
                try {
                    if (!["flip-x", "flip-y", "cw", "ccw", "180"].includes(mode)) throw new Error();
                    const image = readPng(ctx, data);
                    if (image.width * image.height > 16384) throw new Error();
                    const swap = mode === "cw" || mode === "ccw";
                    const width = swap ? image.height : image.width;
                    const height = swap ? image.width : image.height;
                    const rgba = new Uint8Array(width * height * 4);
                    for (let y = 0; y < image.height; y++) {
                        for (let x = 0; x < image.width; x++) {
                            let nx = x, ny = y;
                            if (mode === "cw") { nx = image.height - 1 - y; ny = x; }
                            else if (mode === "ccw") { nx = y; ny = image.width - 1 - x; }
                            else {
                                if (mode === "flip-x" || mode === "180") nx = image.width - 1 - x;
                                if (mode === "flip-y" || mode === "180") ny = image.height - 1 - y;
                            }
                            const i = 4 * (y * image.width + x);
                            rgba.set(image.rgba.subarray(i, i + 4), 4 * (ny * width + nx));
                        }
                    }
                    copyPng(ctx, { width, height, rgba });
                } catch {
                    ctx.ui.toast("Use flip-x, flip-y, cw, ccw or 180 and a static PNG up to 16384 pixels.");
                }
                return "";
            }
        });
    }
});
