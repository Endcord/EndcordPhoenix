// Silent Typing: Discord stops telling anyone you're typing. Other people's typing indicators are left alone — Hide
// Typing is the one for those.

export default definePlugin({
    name: "Silent Typing",
    description: "Stops Discord from telling others when you are typing.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    start(ctx) {
        // Discord announces typing with POST /channels/<id>/typing; dropping the request is the whole feature
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/typing" }, () => false);
    }
});
