const id = value => typeof value === "string" && /^[1-9]\d{0,19}$/.test(value) && BigInt(value) <= 0xffffffffffffffffn;

export default definePlugin({
    apiVersion: 2,
    name: "Copy Message Link",
    description: "Copy a canonical Discord message link from its native message menu",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Chat", "Utility", "new"],
    permissions: ["state", "clipboard", "ui-actions"],
    start(ctx) {
        ctx.ui.contextMenu("message", { label: "Copy Message Link" }, message => {
            const channel = ctx.state.get("channel", message.channelId);
            const guild = id(channel?.guild_id) ? channel.guild_id : [1, 3].includes(channel?.type) ? "@me" : null;
            if (!guild || !id(message.channelId) || !id(message.id)) {
                ctx.ui.toast("A link can't be made until the channel has been observed.");
                return;
            }
            ctx.ui.copy(`https://discord.com/channels/${guild}/${message.channelId}/${message.id}`);
            ctx.ui.toast("Message link copied.");
        });
    }
});
