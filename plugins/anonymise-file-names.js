// AnonymiseFileNames: Endcord's AnonymiseFileNames on Phoenix. A file you send is posted under another name: random
// characters, a name you choose, or the time, keeping its extension (".tar.gz" and the like whole). The name is changed
// in the message Phoenix sends, which is the name everyone sees. (Endcord also adds a per-file button to keep a name;
// Phoenix draws its upload bar itself, so here it is the switch below for every file.)

const Methods = { Random: 0, Consistent: 1, Timestamp: 2 };
const tarExtMatcher = /\.tar\.\w+$/;
const CHARS = "0123456789bdfhjkmnpqrstvwxz";

export default definePlugin({
    name: "AnonymiseFileNames",
    description: "Anonymise uploaded file names",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Utility"],
    settings: {
        anonymiseByDefault: { type: "boolean", default: true, description: "Whether to anonymise file names by default" },
        method: {
            type: "select",
            default: Methods.Random,
            description: "Anonymising method",
            options: [
                { label: "Random Characters", value: Methods.Random },
                { label: "Consistent", value: Methods.Consistent },
                { label: "Timestamp", value: Methods.Timestamp }
            ]
        },
        randomisedLength: { type: "number", default: 7, min: 1, max: 64, description: "Random characters length" },
        consistent: { type: "string", default: "image", description: "Consistent filename" }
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
