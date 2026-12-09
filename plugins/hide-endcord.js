// Hide Endcord: F8 hides what Endcord adds to Discord's settings, and F8 again brings it back. In Phoenix that is the
// Endcord Settings group in the settings list; plugins keep working, and badges stay (CustomProfile's and GlobalBadges'
// are part of the profiles plugins show, not of Endcord's own interface). Turning the plugin off brings it back too.
// Endcord catches F8 on Discord's own window (no other key combination), so Discord doesn't see that press.

export default definePlugin({
    name: "Hide Endcord",
    description: "Press F8 to hide or bring back Endcord's settings and buttons. Plugins keep working, and badges stay.",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["popular"],
    start() {
        // The loader handles F8 while this plugin is on
    }
});
