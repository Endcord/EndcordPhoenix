export default definePlugin({
    apiVersion: 2,
    name: "Friend Status",
    description: "/friendstatus shows the latest observed friend presence by user ID, without tracking history",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "social",
    tags: ["Friends", "Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "friendstatus",
            description: "Read an observed friend's status",
            options: [{ name: "id", description: "Friend user ID", type: "string" }],
            execute: args => {
                const userId = args.id || "";
                if (!/^[1-9]\d{0,19}$/.test(userId) || ctx.state.get("relationship", userId)?.type !== 1) {
                    ctx.ui.toast("Give the ID of an observed friend.");
                    return "";
                }
                const user = ctx.state.get("user", userId);
                const name = (user?.global_name || user?.username || userId).replace(/\s+/g, " ").slice(0, 60);
                const status = ctx.state.get("presence", `@me:${userId}`)?.status;
                ctx.ui.toast(status ? `${name}: ${status} (latest observed friend presence)` : `${name}: friend presence hasn't been observed.`);
                return "";
            }
        });
    }
});
