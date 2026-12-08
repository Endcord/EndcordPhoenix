// Hide Endcord: F8 hides everything Endcord shows, and F8 again brings it back. In Phoenix that is the Endcord Settings
// group in the settings list; plugins keep working. Turning the plugin off brings it back too. Endcord catches F8 on
// Discord's own window (no other key combination), so Discord doesn't see that press.

export default definePlugin({
    name: "Hide Endcord",
    description: "Press F8 to hide or bring back everything Endcord shows: buttons, icons, menu entries, badges and settings. Plugins keep working.",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["popular"],
    start() {
        // The loader handles F8 while this plugin is on
    }
});
