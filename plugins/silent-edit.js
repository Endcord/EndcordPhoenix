// Your edits reach Discord without their edit time. Everyone else still sees the label.

export default definePlugin({
    apiVersion: 2,
    name: "SilentEdit",
    description: "Hides \"(edited)\" on your own edited messages, for you only. Nothing is deleted or resent.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    permissions: ["gateway-write"],
    start(ctx) {
        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            const me = ctx.discord.me()?.id;
            if (!me || message.author?.id !== me || !message.edited_timestamp) return;
            return { ...message, edited_timestamp: null };
        });
    }
});
