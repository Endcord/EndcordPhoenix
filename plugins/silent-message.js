// Endcord's SilentMessageToggle is a button in the chat bar. Phoenix doesn't let plugins add buttons there, so this
// one is a command: /silent writes the @silent prefix Discord already understands.

export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "Silent Message",
    description: "/silent sends a message with @silent so it makes no sound or notification",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Commands", "Notifications"],
    start(ctx) {
        ctx.commands.register({
            name: "silent",
            description: "Send a message quietly: /silent words",
            options: [{ name: "message", description: "What to send", type: "string", required: true }],
            execute: args => {
                const text = String(args.message ?? "").trim();
                if (!text) {
                    ctx.ui.toast("Write what to send after /silent");
                    return;
                }
                return /^@silent(?:\s|$)/i.test(text) ? text : `@silent ${text}`;
            }
        });
    }
});
