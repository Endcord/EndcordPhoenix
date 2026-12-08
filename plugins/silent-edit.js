// SilentEdit: Endcord's SilentEdit on Phoenix. Your own edited messages don't show "(edited)" for you: an edit of yours
// reaches Discord without its edit time. Nothing is deleted or resent, and everyone else still sees the label.

export default definePlugin({
    name: "SilentEdit",
    description: "Hides the '(edited)' label on your own edited messages. The message stays: nothing is deleted or resent.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    start(ctx) {
        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            const me = ctx.discord.me()?.id;
            if (!me || message.author?.id !== me || !message.edited_timestamp) return;
            return { ...message, edited_timestamp: null };
        });
    }
});
