// Endcord's StickerBlocker swaps the sticker for a GIF through a right-click menu. Phoenix has no menu hook here, so
// the IDs are a setting and blocked stickers are taken out of the message before Discord sees it.

export default definePlugin({
    apiVersion: 2,
    name: "Sticker Blocker",
    description: "Hides stickers by ID, as if they weren't in the message",
    authors: [{ name: "rootpoi" }, { name: "kraethis" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Chat", "Emotes", "Utility"],
    permissions: ["gateway-write"],
    settings: {
        blockedStickers: {
            type: "string",
            default: "",
            description: "Sticker IDs to hide, separated by commas",
            placeholder: "123456789, 987654321"
        }
    },
    start(ctx) {
        const blocked = () => new Set(String(ctx.settings.blockedStickers).split(/[\s,]+/).map(id => id.trim()).filter(Boolean));
        const strip = message => {
            const items = message.sticker_items;
            const ids = blocked();
            if (!Array.isArray(items) || !items.length || !ids.size) return;
            const kept = items.filter(sticker => !ids.has(String(sticker?.id ?? "")));
            if (kept.length === items.length) return;
            if (kept.length) return { ...message, sticker_items: kept };
            const hasContent = Boolean(message.content) || Boolean(message.attachments?.length) || Boolean(message.embeds?.length);
            if (hasContent) return { ...message, sticker_items: [] };
            return null;
        };
        ctx.gateway.intercept("MESSAGE_CREATE", strip);
        ctx.gateway.intercept("MESSAGE_UPDATE", strip);
    }
});
