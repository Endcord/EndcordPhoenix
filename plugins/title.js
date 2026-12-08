// Title: Endcord's Title on Phoenix. Discord's window is called what you choose ("Endcord" by default), in the taskbar
// and Alt+Tab. Turning the plugin off gives Discord its own title back.

export default definePlugin({
    name: "Title",
    description: "Replaces the window title prefix",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "appearance",
    tags: ["Customisation"],
    settings: {
        title: { type: "string", default: "Endcord", description: "Window title prefix" }
    },
    start(ctx) {
        const apply = () => ctx.ui.setTitle(ctx.settings.title || "");
        apply();
        ctx.onSettingsChange(apply);
    }
});
