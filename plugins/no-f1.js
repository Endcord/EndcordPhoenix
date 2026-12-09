export default definePlugin({
    name: "NoF1",
    description: "Disables F1 help bind",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Utility"],
    start(ctx) {
        ctx.ui.blockKey("F1");
    }
});
