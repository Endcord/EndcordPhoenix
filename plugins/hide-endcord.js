// F8 hides the Endcord Settings group. F8 again, or turning this plugin off, brings it back. Plugin badges are part of
// the profiles, not Endcord's interface, so they stay. Plain F8 on Discord's window is swallowed, so Discord never sees it.

export default definePlugin({
    apiVersion: 2,
    permissions: [],
    name: "Hide Endcord",
    description: "Press F8 to hide or show Endcord without disabling plugins.",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["popular"],
    start() {
        // The loader handles F8 while this plugin is on
    }
});
