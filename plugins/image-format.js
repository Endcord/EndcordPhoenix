export default definePlugin({
    apiVersion: 2,
    name: "ImageFormat",
    description: "Convert a small static image to PNG or GIF locally",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "imageformat",
            description: "Convert a small static image to PNG or GIF locally",
            options: [{ name: "format", description: "png or gif", type: "string" }, { name: "data", description: "Base64 image or data URI", type: "string" }],
            execute: ({ format, data }) => {
                try {
                    if (!["png", "gif"].includes(format) || !data || data.length > 4000) throw new Error();
                    const mime = /^data:image\/(png|jpeg|webp|gif);base64,/.exec(data);
                    const encoded = mime ? data.slice(mime[0].length) : data;
                    const binary = atob(encoded);
                    const canonical = btoa(binary);
                    if (encoded !== canonical && encoded !== canonical.replace(/=+$/, "")) throw new Error();
                    const kind = binary.startsWith("\x89PNG\r\n\x1a\n") ? "png" :
                        binary.startsWith("\xff\xd8\xff") ? "jpeg" :
                        binary.startsWith("GIF87a") || binary.startsWith("GIF89a") ? "gif" :
                        binary.startsWith("RIFF") && binary.slice(8, 12) === "WEBP" ? "webp" : null;
                    if (!kind || (mime && mime[1] !== kind)) throw new Error();
                    const decoders = { png: ctx.media.decodePng, jpeg: ctx.media.decodeJpeg, webp: ctx.media.decodeWebp, gif: ctx.media.decodeGif };
                    const image = decoders[kind](Uint8Array.from(binary, c => c.charCodeAt(0)));
                    const bytes = format === "png" ? ctx.media.encodePng(image) : ctx.media.encodeGif(image);
                    if (bytes.length > 12000) throw new Error();
                    ctx.ui.copy(`data:image/${format};base64,` + btoa(Array.from(bytes, b => String.fromCharCode(b)).join("")));
                    ctx.ui.toast(format === "gif" ? "Copied static GIF. GIF uses a limited palette and binary transparency." : "Copied PNG data URI.");
                } catch {
                    ctx.ui.toast("Use png or gif and a valid static image up to 4000 characters; output must fit the clipboard limit.");
                }
                return "";
            }
        });
    }
});
