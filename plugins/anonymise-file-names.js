// Renames the files you send and keeps their extension, ".tar.gz" included. Phoenix draws its own upload bar, so
// Endcord's per-file keep-name button is one switch for every file here.

const Methods = { Random: 0, Consistent: 1, Timestamp: 2 };
const tarExtMatcher = /\.tar\.\w+$/;
const CHARS = "0123456789bdfhjkmnpqrstvwxz";

export default definePlugin({
    apiVersion: 2,
    name: "AnonymiseFileNames",
    description: "Anonymize uploaded file names",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Utility"],
    permissions: ["gateway-write"],
    settings: {
        anonymiseByDefault: { type: "boolean", default: true, description: "Anonymize the names of files you send" },
        method: {
            type: "select",
            default: Methods.Random,
            description: "New name",
            options: [
                { label: "Random characters", value: Methods.Random },
                { label: "Consistent", value: Methods.Consistent },
                { label: "Timestamp", value: Methods.Timestamp }
            ]
        },
        randomisedLength: { type: "number", default: 7, min: 1, max: 64, description: "Number of random characters" },
        consistent: { type: "string", default: "image", description: "Name to use with Consistent" }
    },
    start(ctx) {
        const anonymise = filename => {
            const tarMatch = tarExtMatcher.exec(filename);
            const extIdx = tarMatch?.index ?? filename.lastIndexOf(".");
            const ext = extIdx !== -1 ? filename.slice(extIdx) : "";
            switch (ctx.settings.method) {
                case Methods.Consistent:
                    return ctx.settings.consistent + ext;
                case Methods.Timestamp:
                    return Date.now() + ext;
                default:
                    return Array.from({ length: ctx.settings.randomisedLength }, () => CHARS[Math.floor(Math.random() * CHARS.length)]).join("") + ext;
            }
        };
        ctx.gateway.onSend("ATTACHMENT", attachment => {
            if (!ctx.settings.anonymiseByDefault || typeof attachment.filename !== "string") return;
            return { ...attachment, filename: anonymise(attachment.filename) };
        });
    }
});
