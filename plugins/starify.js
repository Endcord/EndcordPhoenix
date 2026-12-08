// Starify: Endcord's Starify on Phoenix. Typed as a message, "/starify …" is sent as what the command makes of it (Phoenix's own command list doesn't take Endcord's, so the command is read from the message as you send it).

export default definePlugin({
    name: "Starify",
    description: "Adds /starify to wrap your message in sparkles ｡ﾟ☆.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({ name: "starify", description: "Decorate your message with sparkles", options: [{ name: "message", description: "The message", type: "string", required: true }], execute: args => `✦ﾟ｡⋆ ${args.message} ⋆｡ﾟ✦` });
    }
});
