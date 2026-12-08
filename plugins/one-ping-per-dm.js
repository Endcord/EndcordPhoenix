// OnePingPerDM: Endcord's OnePingPerDM on Phoenix. In DMs, only the first unread message from someone pings; the ones
// after it arrive silent (Discord's "suppress notifications" flag) until you read the DM, which Discord tells this
// client as MESSAGE_ACK. Mentions and @everyone can still ping, as you choose.

const DM = 1;
const GROUP_DM = 3;
const SUPPRESS_NOTIFICATIONS = 1 << 12;

export default definePlugin({
    name: "OnePingPerDM",
    description: "If unread messages are sent by a user in DMs multiple times, you'll only receive one audio ping. Read the messages to reset the limit",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Notifications", "Customisation"],
    settings: {
        channelToAffect: {
            type: "select",
            default: "both_dms",
            description: "Select the type of DM for the plugin to affect",
            options: [{ label: "Both", value: "both_dms" }, { label: "User DMs", value: "user_dm" }, { label: "Group DMs", value: "group_dm" }]
        },
        allowMentions: { type: "boolean", default: false, description: "Receive audio pings for @mentions" },
        allowEveryone: { type: "boolean", default: false, description: "Receive audio pings for @everyone and @here in group DMs" }
    },
    start(ctx) {
        // DM channel -> its type, and the DMs with an unread message already pinged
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
                // Writing in a DM reads it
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
