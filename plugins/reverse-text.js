// ReverseText: Endcord's ReverseText on Phoenix. Typed as a message, "/reverse …" is sent as what the command makes of it (Phoenix's own command list doesn't take Endcord's, so the command is read from the message as you send it).

export default definePlugin({
    name: "ReverseText",
    description: "/reverse flips your message backwards.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({ name: "reverse", description: "Reverse your text", options: [{ name: "message", description: "The message", type: "string", required: true }], execute: args => [...args.message].reverse().join("") });
    }
});
