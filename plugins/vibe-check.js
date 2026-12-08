// VibeCheck: Endcord's VibeCheck on Phoenix. Typed as a message, "/vibe …" is sent as what the command makes of it (Phoenix's own command list doesn't take Endcord's, so the command is read from the message as you send it).

const VIBES = [
    "✦ the vibes are immaculate ✦",
    "🌴 endless summer, endless mall 🌴",
    "📼 rewinding to a time that never was 📼",
    "🛍️ welcome to the mall, population: you 🛍️",
    "🌅 chasing a sunset that never sets 🌅",
    "💾 saving your aesthetic... done 💾",
    "🪩 disco ball energy detected 🪩",
    "🌊 floating on a sea of neon 🌊",
    "☎️ this call is being routed through 1987 ☎️",
    "🍹 sipping something pink by the fountain 🍹"
];

export default definePlugin({
    name: "VibeCheck",
    description: "Adds /vibe to drop a random vaporwave mood into chat.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({ name: "vibe", description: "Send a random vaporwave vibe", options: [], execute: () => VIBES[Math.floor(Math.random() * VIBES.length)] });
    }
});
