// Silent Typing: others don't see that you are typing. Endcord's SilentTyping, on Phoenix: while it is on, Discord never
// sends "typing" for you; your messages still send as usual. "Toggle functionality" turns the hiding off without turning
// the plugin off. (Endcord's chat bar icon and its menu entry have no place to go in Phoenix's own chat box.)

export default definePlugin({
    name: "Silent Typing",
    description: "Hide that you are typing",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "3.0.0",
    category: "privacy",
    tags: ["popular", "Chat", "Privacy"],
    settings: {
        isEnabled: { type: "boolean", default: true, description: "Toggle functionality" }
    },
    start(ctx) {
        // The request Discord sends while you type; blocked, nobody sees "… is typing" for you
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/typing" }, () => (ctx.settings.isEnabled ? false : undefined));
    }
});
