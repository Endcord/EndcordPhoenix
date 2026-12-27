function timestamp(value) {
    if (typeof value !== "string" || !/^[1-9]\d{0,19}$/.test(value)) return null;
    const n = BigInt(value);
    if (n > 0xffffffffffffffffn) return null;
    return new Date(Number((n >> 22n) + 1420070400000n)).toISOString();
}

export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "Snowflake Inspector",
    description: "/idinfo or the message menu shows the UTC creation time encoded in a Discord ID",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Chat", "Utility", "new"],
    start(ctx) {
        const show = id => {
            const time = timestamp(id);
            ctx.ui.toast(time ? `Encoded creation time: ${time}` : "Give a valid Discord snowflake ID.");
        };
        ctx.commands.register({
            name: "idinfo",
            description: "Read the creation timestamp encoded in an ID",
            options: [{ name: "id", description: "Discord ID", type: "string" }],
            execute: args => {
                show(args.id);
                return "";
            }
        });
        ctx.ui.contextMenu("message", { label: "Message Creation Time" }, message => show(message.id));
    }
});
