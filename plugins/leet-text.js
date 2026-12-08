// LeetText: Endcord's LeetText on Phoenix. Typed as a message, "/leet …" is sent as what the command makes of it (Phoenix's own command list doesn't take Endcord's, so the command is read from the message as you send it).

const SWAPS = { a: "4", e: "3", i: "1", o: "0", s: "5", t: "7", b: "8", g: "9", l: "1" };

export default definePlugin({
    name: "LeetText",
    description: "/leet rewrites your message in 1337 5p34k.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({
            name: "leet",
            description: "Convert to leetspeak",
            options: [{ name: "message", description: "The message", type: "string", required: true }],
            execute: args => args.message.replace(/[aeiostbgl]/gi, c => SWAPS[c.toLowerCase()])
        });
    }
});
