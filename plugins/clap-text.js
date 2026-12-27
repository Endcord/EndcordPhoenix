export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "ClapText",
    description: "/clap puts a clap emoji between your words",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({
            name: "clap",
            description: "Put a clap emoji between words",
            options: [{ name: "message", description: "The message", type: "string", required: true }],
            execute: args => args.message.split(/\s+/).filter(Boolean).join(" 👏 ")
        });
    }
});
