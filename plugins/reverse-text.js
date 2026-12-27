export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "ReverseText",
    description: "/reverse flips your message backwards",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({ name: "reverse", description: "Reverse your text", options: [{ name: "message", description: "The message", type: "string", required: true }], execute: args => [...args.message].reverse().join("") });
    }
});
