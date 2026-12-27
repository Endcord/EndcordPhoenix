export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "Title",
    description: "Replaces the window title prefix",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "appearance",
    tags: ["Customization"],
    settings: {
        title: { type: "string", default: "Endcord", description: "Window title prefix" }
    },
    start(ctx) {
        const apply = () => ctx.ui.setTitle(ctx.settings.title || "");
        apply();
        ctx.onSettingsChange(apply);
    }
});
