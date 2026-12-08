// Hide Typing: others don't see you typing. Discord never sends "typing" for you while it's on; your messages still
// send as usual. It can hide when others type, too.

export default definePlugin({
    name: "Hide Typing",
    description: "Others don't see you typing. Can hide when others type, too.",
    authors: [{ name: "Endcord" }],
    version: "2.0.0",
    category: "privacy",
    tags: ["popular"],
    settings: {
        hideOthers: { type: "boolean", default: false, description: "Also hide when others type" }
    },
    start(ctx) {
        // The request Discord sends while you type; blocked, nobody sees "… is typing" for you
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/typing" }, () => false);

        let others = null;
        const follow = () => {
            if (ctx.settings.hideOthers && !others) {
                others = ctx.gateway.intercept("TYPING_START", () => null);
            } else if (!ctx.settings.hideOthers && others) {
                others();
                others = null;
            }
        };
        follow();
        ctx.onSettingsChange(follow);
    }
});
