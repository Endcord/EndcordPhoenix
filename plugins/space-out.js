export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "SpaceOut",
    description: "/spaceout p u t s   s p a c e s   between every letter",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({ name: "spaceout", description: "Space out every letter", options: [{ name: "message", description: "The message", type: "string", required: true }], execute: args => args.message.split("").join(" ") });
    }
});
