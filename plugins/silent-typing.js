// Endcord's chat bar toggle has no place in Phoenix's chat box, so the switch is in the settings.

export default definePlugin({
    apiVersion: 2,
    name: "Silent Typing",
    description: "Hide that you are typing",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "3.0.0",
    category: "privacy",
    tags: ["popular", "Chat", "Privacy"],
    permissions: ["requests"],
    settings: {
        isEnabled: { type: "boolean", default: true, description: "Hide typing" }
    },
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/typing" }, () => (ctx.settings.isEnabled ? false : undefined));
    }
});
