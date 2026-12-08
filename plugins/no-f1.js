// NoF1: Endcord's NoF1 on Phoenix. F1 no longer opens Discord's help: the key is held back from Discord's window while
// the plugin runs.

export default definePlugin({
    name: "NoF1",
    description: "Disables F1 help bind.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Utility"],
    start(ctx) {
        ctx.ui.blockKey("F1");
    }
});
