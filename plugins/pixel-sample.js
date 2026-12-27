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
    name: "PixelSample",
    description: "Copy the RGBA hex color of a PNG pixel",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "pixelsample",
            description: "Copy the RGBA hex color of a PNG pixel",
            options: [{ name: "point", description: "x,y (zero-based)", type: "string" }, { name: "data", description: "PNG base64 or data URI", type: "string" }],
            execute: ({ point, data }) => {
                try {
                    if (!/^\d{1,3},\d{1,3}$/.test(point)) throw new Error();
                    const [x, y] = point.split(",").map(Number);
                    const image = readPng(ctx, data);
                    if (x >= image.width || y >= image.height) throw new Error();
                    const i = 4 * (y * image.width + x);
                    const hex = "#" + Array.from(image.rgba.subarray(i, i + 4), b => b.toString(16).padStart(2, "0")).join("");
                    ctx.ui.copy(hex);
                    ctx.ui.toast(`Pixel (${x},${y}): ${hex} copied (RGBA).`);
                } catch {
                    ctx.ui.toast("Give x,y inside a valid static PNG.");
                }
                return "";
            }
        });
    }
});
