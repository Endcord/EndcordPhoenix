function formatOf(bytes) {
    if (bytes.startsWith("\x89PNG\r\n\x1a\n")) return "png";
    if (bytes.startsWith("\xff\xd8\xff")) return "jpeg";
    if (bytes.startsWith("GIF87a") || bytes.startsWith("GIF89a")) return "gif";
    if (bytes.startsWith("RIFF") && bytes.slice(8, 12) === "WEBP") return "webp";
    return null;
}

export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "ImageProbe",
    description: "Inspects a small pasted base64 PNG, JPEG, WebP or GIF with the in-memory media decoders",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    start(ctx) {
        ctx.commands.register({
            name: "imageprobe",
            description: "Show dimensions and transparency of pasted image base64",
            options: [{ name: "data", description: "Base64 image or image data URI (up to 4000 characters)", type: "string" }],
            execute: ({ data }) => {
                try {
                    if (typeof data !== "string" || data.length > 4000) throw new Error();
                    const mime = /^data:image\/(png|jpeg|webp|gif);base64,/.exec(data);
                    const encoded = mime ? data.slice(mime[0].length) : data;
                    if (!/^[A-Za-z0-9+/]+={0,2}$/.test(encoded)) throw new Error();
                    const binary = atob(encoded);
                    const canonical = btoa(binary);
                    if (encoded !== canonical && encoded !== canonical.replace(/=+$/, "")) throw new Error();
                    const format = formatOf(binary);
                    if (!format || (mime && mime[1] !== format)) throw new Error();
                    const bytes = Uint8Array.from(binary, c => c.charCodeAt(0));
                    const decoders = { png: ctx.media.decodePng, jpeg: ctx.media.decodeJpeg, webp: ctx.media.decodeWebp, gif: ctx.media.decodeGif };
                    const image = decoders[format](bytes);
                    let transparent = 0;
                    for (let i = 3; i < image.rgba.length; i += 4) if (image.rgba[i] < 255) transparent++;
                    ctx.ui.toast(`${format.toUpperCase()} ${image.width}x${image.height}, ${binary.length} encoded bytes, ${transparent} non-opaque pixel${transparent === 1 ? "" : "s"}`);
                } catch {
                    ctx.ui.toast("Give a valid static PNG, JPEG, WebP or GIF in base64, up to 4000 characters.");
                }
                return "";
            }
        });
    }
});
