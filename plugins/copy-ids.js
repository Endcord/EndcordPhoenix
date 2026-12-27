export default definePlugin({
    apiVersion: 2,
    name: "Copy IDs",
    description: "Adds Copy Message ID and Copy Channel ID to the message menu",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Chat", "Utility"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.ui.messageMenu("Copy Message ID", message => ctx.ui.copy(message.id));
        ctx.ui.messageMenu("Copy Channel ID", message => ctx.ui.copy(message.channelId));
    }
});
