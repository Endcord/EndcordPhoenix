// ShipCalc: Endcord's ShipCalc on Phoenix. Typed as a message, "/ship …" is sent as what the command makes of it (Phoenix's own command list doesn't take Endcord's, so the command is read from the message as you send it). Two names: "/ship Alice Bob".

// Stable per name pair, so the same couple always gets the same score
function score(a, b) {
    const s = [a.trim().toLowerCase(), b.trim().toLowerCase()].sort().join("💕");
    let h = 0;
    for (let i = 0; i < s.length; i++) h = (h * 31 + s.charCodeAt(i)) >>> 0;
    return h % 101;
}

export default definePlugin({
    name: "ShipCalc",
    description: "/ship rates the love between two people.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({
            name: "ship",
            description: "Calculate a love percentage between two people",
            options: [{ name: "a", description: "Person one", type: "string", required: true }, { name: "b", description: "Person two", type: "string", required: true }],
            execute: args => {
                const pct = score(args.a, args.b);
                const heart = pct > 80 ? "💞" : pct > 50 ? "💖" : pct > 25 ? "💗" : "💔";
                return `${heart} **${args.a}** + **${args.b}** = **${pct}%**`;
            }
        });
    }
});
