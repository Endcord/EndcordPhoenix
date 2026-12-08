// ClapText: Endcord's ClapText on Phoenix. Typed as a message, "/clap …" is sent as what the command makes of it (Phoenix's own command list doesn't take Endcord's, so the command is read from the message as you send it).

export default definePlugin({
    name: "ClapText",
    description: "Adds /clap to 👏 put 👏 claps 👏 between 👏 your 👏 words.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({
            name: "clap",
            description: "Put 👏 claps 👏 between 👏 words",
            options: [{ name: "message", description: "The message", type: "string", required: true }],
            execute: args => args.message.split(/\s+/).filter(Boolean).join(" 👏 ")
        });
    }
});
