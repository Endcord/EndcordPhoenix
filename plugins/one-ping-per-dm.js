// Later messages get Discord's suppress-notifications flag until MESSAGE_ACK says you read the DM.

const DM = 1;
const GROUP_DM = 3;
const SUPPRESS_NOTIFICATIONS = 1 << 12;

export default definePlugin({
    apiVersion: 2,
    name: "OnePingPerDM",
    description: "Only the first unread message in a DM pings you. Reading the DM resets it.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Notifications", "Customization"],
    permissions: ["gateway-read", "gateway-write"],
    settings: {
        channelToAffect: {
            type: "select",
            default: "both_dms",
            description: "Which DMs this applies to",
            options: [{ label: "Both", value: "both_dms" }, { label: "User DMs", value: "user_dm" }, { label: "Group DMs", value: "group_dm" }]
        },
        allowMentions: { type: "boolean", default: false, description: "Receive audio pings for @mentions" },
        allowEveryone: { type: "boolean", default: false, description: "Receive audio pings for @everyone and @here in group DMs" }
    },
    start(ctx) {
        // DM channel -> type, and the DMs that already pinged since you last read them
        const types = new Map();
        const pinged = new Set();
        ctx.gateway.on("READY", ready => {
            for (const channel of ready.private_channels ?? []) types.set(String(channel.id), Number(channel.type));
        });
        ctx.gateway.on("CHANNEL_CREATE", channel => types.set(String(channel.id), Number(channel.type)));
        ctx.gateway.on("MESSAGE_ACK", ack => pinged.delete(String(ack.channel_id)));

        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            const channelId = String(message.channel_id);
            const type = types.get(channelId) ?? (message.guild_id ? null : DM);
            const me = ctx.discord.me()?.id;
            if (message.author?.id === me) {
                // writing in a DM reads it
                pinged.delete(channelId);
                return;
            }
            const s = ctx.settings;
            if (
                (type !== DM && type !== GROUP_DM) ||
                (type === DM && s.channelToAffect === "group_dm") ||
                (type === GROUP_DM && s.channelToAffect === "user_dm") ||
                (s.allowMentions && (message.mentions ?? []).some(mention => mention.id === me)) ||
                (s.allowEveryone && message.mention_everyone)
            ) {
                return;
            }
            if (!pinged.has(channelId)) {
                pinged.add(channelId);
                return;
            }
            return { ...message, flags: (message.flags ?? 0) | SUPPRESS_NOTIFICATIONS };
        });
    }
});
