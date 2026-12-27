const MAX_RECENT = 512;
const snowflake = value => typeof value === "string" && /^\d{1,20}$/.test(value);
const dimension = value => Number.isSafeInteger(value) && value > 0 && value <= 100000;

export default definePlugin({
    apiVersion: 2,
    name: "AttachmentFacts",
    description: "Shows reported sizes and dimensions of attachments on recent observed messages without downloading them",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Chat", "Utility", "new"],
    permissions: ["gateway-read", "ui-actions"],
    start(ctx) {
        const facts = new Map();
        const key = message => `${message.channel_id}:${message.id}`;
        if (!ctx.ui.contextMenu("message", { label: "Attachment Facts" }, ({ id, channelId }) => {
            const entry = facts.get(`${channelId}:${id}`);
            if (!entry) {
                ctx.ui.toast("Attachment details haven't been observed for this message.");
                return;
            }
            if (!entry.count) {
                ctx.ui.toast("No reported attachments.");
                return;
            }
            const result = [`${entry.count} reported attachment${entry.count === 1 ? "" : "s"}`];
            if (entry.known) result.push(`${entry.known === entry.count ? "Total" : "Known sizes"}: ${entry.bytes} bytes`);
            if (entry.dimensions.length) result.push("Reported dimensions: " + entry.dimensions.join(", "));
            if (entry.truncated) result.push("Showing a limited set of metadata.");
            ctx.ui.toast(result.join("\n"));
        })) return;

        const remember = message => {
            if (!snowflake(message.id) || !snowflake(message.channel_id) || !Array.isArray(message.attachments)) return;
            const old = facts.get(key(message));
            const dimensions = [];
            let bytes = 0, known = 0, withDimensions = 0;
            for (const attachment of message.attachments.slice(0, 32)) {
                if (!attachment || typeof attachment !== "object") continue;
                if (Number.isSafeInteger(attachment.size) && attachment.size >= 0 && Number.isSafeInteger(bytes + attachment.size)) {
                    bytes += attachment.size;
                    known++;
                }
                if (dimension(attachment.width) && dimension(attachment.height)) {
                    withDimensions++;
                    if (dimensions.length < 5) dimensions.push(`${attachment.width}x${attachment.height}`);
                }
            }
            facts.delete(key(message));
            facts.set(key(message), { guild: snowflake(message.guild_id) ? message.guild_id : old?.guild, count: message.attachments.length, bytes, known, dimensions, truncated: message.attachments.length > 32 || withDimensions > 5 });
            if (facts.size > MAX_RECENT) facts.delete(facts.keys().next().value);
        };
        ctx.gateway.on("MESSAGE_CREATE", remember);
        ctx.gateway.on("MESSAGE_UPDATE", remember);
        const clearChannel = channel => {
            if (!snowflake(channel)) return;
            for (const id of facts.keys()) if (id.startsWith(`${channel}:`)) facts.delete(id);
        };
        ctx.gateway.on("MESSAGE_DELETE", message => {
            if (snowflake(message.channel_id) && snowflake(message.id)) facts.delete(key(message));
        });
        ctx.gateway.on("MESSAGE_DELETE_BULK", event => {
            if (!snowflake(event.channel_id) || !Array.isArray(event.ids)) return;
            if (event.ids.length > MAX_RECENT) return clearChannel(event.channel_id);
            for (const id of event.ids) if (snowflake(id)) facts.delete(`${event.channel_id}:${id}`);
        });
        ctx.gateway.on("CHANNEL_DELETE", channel => clearChannel(channel.id));
        ctx.gateway.on("THREAD_DELETE", channel => clearChannel(channel.id));
        ctx.gateway.on("GUILD_DELETE", guild => {
            if (!snowflake(guild.id)) return;
            for (const [id, entry] of facts) if (entry.guild === guild.id) facts.delete(id);
        });
        ctx.gateway.on("READY", () => facts.clear());
    }
});
