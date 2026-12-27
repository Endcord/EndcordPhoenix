// Endcord's ClientSideBlock also hides voice channels, role headers and blocked Discord users. Phoenix doesn't expose
// those stores, so this version hides the messages, replies and typing of users you list, in the servers you pick.

export default definePlugin({
    apiVersion: 2,
    name: "Client-Side Block",
    description: "Hides messages, replies and typing from chosen users without blocking them on Discord",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "filters",
    tags: ["Chat", "Privacy", "Utility"],
    permissions: ["gateway-write"],
    settings: {
        usersToBlock: {
            type: "string",
            default: "",
            description: "User IDs to hide, separated by commas",
            placeholder: "123456789012345678"
        },
        hideTyping: { type: "boolean", default: true, description: "Also hide typing indicators" },
        guildBlackList: { type: "string", default: "", description: "Servers where this plugin does nothing", placeholder: "Server IDs, separated by commas" },
        guildWhiteList: { type: "string", default: "", description: "Servers where it runs, if set, separated by commas" }
    },
    start(ctx) {
        let users = new Set();
        let black = new Set();
        let white = new Set();
        const rebuild = () => {
            const split = value => new Set(String(value ?? "").split(/[\s,]+/).map(id => id.trim()).filter(Boolean));
            users = split(ctx.settings.usersToBlock);
            black = split(ctx.settings.guildBlackList);
            white = split(ctx.settings.guildWhiteList);
        };
        rebuild();
        ctx.onSettingsChange(rebuild);

        const active = guildId => {
            const guild = guildId == null ? "" : String(guildId);
            if (guild && black.has(guild)) return false;
            if (white.size && !white.has(guild)) return false;
            return true;
        };
        const hiddenIds = new Set();
        const remember = id => {
            if (id == null) return;
            hiddenIds.add(String(id));
            if (hiddenIds.size > 2000) hiddenIds.delete(hiddenIds.values().next().value);
        };
        const cleanReply = message => {
            const refId = message.message_reference?.message_id;
            const refAuthor = message.referenced_message?.author?.id;
            if (!(refId != null && hiddenIds.has(String(refId))) && !(refAuthor != null && users.has(String(refAuthor)))) return;
            const { message_reference: _reference, referenced_message: _referenced, ...rest } = message;
            return rest;
        };

        ctx.gateway.intercept("MESSAGE_CREATE", message => {
            if (!active(message.guild_id)) return;
            const author = String(message.author?.id ?? "");
            if (users.has(author)) {
                remember(message.id);
                return null;
            }
            return cleanReply(message);
        });
        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            if (!active(message.guild_id)) return;
            const author = String(message.author?.id ?? "");
            if (users.has(author)) {
                remember(message.id);
                return ctx.gateway.retype("MESSAGE_DELETE", { id: message.id, channel_id: message.channel_id, guild_id: message.guild_id });
            }
            return cleanReply(message);
        });
        ctx.gateway.intercept("TYPING_START", typing => {
            if (!ctx.settings.hideTyping || !active(typing.guild_id)) return;
            return users.has(String(typing.user_id ?? "")) ? null : undefined;
        });
    }
});
