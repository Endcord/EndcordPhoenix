// No Reply Mention: your replies don't ping the person you reply to. It only changes replies (messages with a
// message_reference); a normal message is untouched.

export default definePlugin({
    name: "No Reply Mention",
    description: "Stops your replies from pinging the person you reply to.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    settings: {
        mention: {
            type: "select",
            default: "never",
            description: "Whether a reply pings the person you reply to",
            options: [
                { label: "Never ping", value: "never" },
                { label: "Always ping", value: "always" }
            ]
        }
    },
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, request => {
            const body = request.body;
            if (!body || !body.message_reference) return;
            const wanted = ctx.settings.mention === "always";
            const allowed = { ...(body.allowed_mentions || {}) };
            if (allowed.replied_user === wanted) return;
            allowed.replied_user = wanted;
            return { ...request, body: { ...body, allowed_mentions: allowed } };
        });
    }
});
