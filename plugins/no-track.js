// No Track: blocks the telemetry Discord's client sends about what you do. It never touches a message or anything you
// asked Discord to do — only the background "science" and "track" reports.

export default definePlugin({
    name: "No Track",
    description: "Blocks Discord's analytics and telemetry requests.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    settings: {
        endpoints: {
            type: "string",
            default: "/science\n/track",
            description: "Request paths to block, one per line or separated by commas"
        }
    },
    start(ctx) {
        const norm = path => (path.startsWith("/") ? path : "/" + path);
        const blocked = () => new Set(ctx.settings.endpoints.split(/[\s,]+/).map(part => part.trim()).filter(Boolean).map(norm));
        ctx.http.onRequest("*", request => {
            if (blocked().has(norm(request.path))) return false;
        });
    }
});
