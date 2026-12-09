// Discord is told your account has Nitro, so its pickers and stream settings open up. Emojis you can't really use go out
// as image links that Endcord users see as emojis again.
// TODO: sending fake stickers (Discord's sticker field isn't reached yet) and the embed-permission notice.

const SIZES = [32, 48, 64, 96, 128, 160, 256, 512];
const EMOJI_LINK = /\/emojis\/(\d+?)\.(png|webp|gif)/;
const STICKER_LINK = /\/stickers\/(\d+?)\./;
const MASKED = /^\[.+?\]\((https?:\/\/.+?)\)$/;

const wordBoundary = (text, offset) => (!text[offset] || /\s/.test(text[offset]) ? "" : " ");

export default definePlugin({
    name: "FakeNitro",
    description: "Send any emoji as a link and stream in Nitro quality without Nitro",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "messages",
    tags: ["popular", "Emotes", "Customization"],
    permissions: ["gateway", "requests", "users"],
    // Users and profiles Discord has already loaded only change after a restart
    restartNeeded: true,
    warning: "Faking Nitro and sending emojis as links go against Discord's terms",
    settings: {
        enableEmojiBypass: { type: "boolean", default: true, description: "Send emojis you can't use as image links" },
        emojiSize: { type: "select", default: 48, description: "Emoji size when sending", options: SIZES.map(size => ({ label: String(size), value: size })) },
        transformEmojis: { type: "boolean", default: true, description: "Show received fake emojis as real ones" },
        transformStickers: { type: "boolean", default: true, description: "Show received fake stickers as real ones" },
        transformCompoundSentence: {
            type: "boolean",
            default: false,
            description: "Also show them as real ones in messages with other text"
        },
        enableStreamQualityBypass: { type: "boolean", default: true, description: "Stream in Nitro quality" },
        useHyperLinks: { type: "boolean", default: true, description: "Send fake emojis as masked links" },
        hyperLinkText: { type: "string", default: "{{NAME}}", description: "Link text, where {{NAME}} is the emoji's name" }
    },
    start(ctx) {
        // emoji id -> { guildId, animated, available, name }, channel id -> guild id
        const emojis = new Map();
        const channelGuild = new Map();

        const realPremium = () => Number(ctx.discord.me()?.premium_type ?? 0);
        const learnGuild = guild => {
            const guildId = String(guild.id);
            for (const emoji of guild.emojis ?? []) {
                emojis.set(String(emoji.id), { guildId, animated: Boolean(emoji.animated), available: emoji.available !== false, name: emoji.name });
            }
            for (const channel of [...(guild.channels ?? []), ...(guild.threads ?? [])]) channelGuild.set(String(channel.id), guildId);
        };
        ctx.gateway.on("READY", ready => (ready.guilds ?? []).forEach(learnGuild));
        ctx.gateway.on("GUILD_CREATE", learnGuild);
        ctx.gateway.on("GUILD_EMOJIS_UPDATE", update => learnGuild({ id: update.guild_id, emojis: update.emojis }));
        const channel = channel => {
            if (channel?.guild_id) channelGuild.set(String(channel.id), String(channel.guild_id));
        };
        ctx.gateway.on("CHANNEL_CREATE", channel);
        ctx.gateway.on("THREAD_CREATE", channel);

        // Discord's pickers and stream settings look at your Nitro
        let nitro = null;
        const followNitro = () => {
            const wanted = (ctx.settings.enableEmojiBypass || ctx.settings.enableStreamQualityBypass) && realPremium() < 2;
            if (wanted && !nitro) nitro = ctx.ui.overrideUser("@me", { premium_type: 2 });
            if (!wanted && nitro) {
                nitro();
                nitro = null;
            }
        };
        followNitro();
        ctx.gateway.on("READY", followNitro);
        ctx.onSettingsChange(followNitro);

        // Endcord's rule. Without Nitro only this server's non-animated emojis are usable.
        const canUseEmote = (emoji, guildId) => {
            if (!emoji || !emoji.available) return false;
            if (realPremium() > 0) return true;
            return !emoji.animated && emoji.guildId === guildId;
        };
        const link = (id, name, animated, text, offset, emojiText) => {
            const size = ctx.settings.emojiSize;
            const url = `https://cdn.discordapp.com/emojis/${id}.${animated ? "gif" : "webp"}?size=${size}&name=${encodeURIComponent(name)}&lossless=true`;
            const label = ctx.settings.hyperLinkText.replaceAll("{{NAME}}", name);
            const shown = ctx.settings.useHyperLinks ? `[${label}](${url})` : url;
            return `${wordBoundary(text, offset - 1)}${shown}${wordBoundary(text, offset + emojiText.length)}`;
        };

        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, request => {
            if (!ctx.settings.enableEmojiBypass || typeof request.body?.content !== "string") return;
            const guildId = channelGuild.get(request.path.split("/")[2]);
            const content = request.body.content.replace(/(?<!\\)<(a)?:(\w+):(\d+)>/gi, (emojiText, animated, name, id, offset, text) => {
                const emoji = emojis.get(id);
                if (emoji && canUseEmote(emoji, guildId)) return emojiText;
                return link(id, name || emoji?.name || "emoji", Boolean(animated), text, offset, emojiText);
            });
            if (content === request.body.content) return;
            return { ...request, body: { ...request.body, content } };
        });

        // Received messages made only of fake emoji and sticker links, or any message with compound sentences on
        const transform = message => {
            if (typeof message?.content !== "string" || !message.content) return;
            const { transformEmojis, transformStickers, transformCompoundSentence } = ctx.settings;
            if (!transformEmojis && !transformStickers) return;
            const items = message.content.split(/\s/);
            if (items.length > 1 && !transformCompoundSentence) return;
            const urls = new Set();
            const stickers = [];
            const content = message.content.replace(/\[[^\]\n]+?\]\((https?:\/\/[^)\s]+)\)|https?:\/\/\S+/g, (whole, masked) => {
                const target = masked ?? whole;
                let url = null;
                try {
                    url = new URL(target);
                } catch {
                    return whole;
                }
                const emoji = target.match(EMOJI_LINK);
                if (transformEmojis && emoji) {
                    urls.add(target);
                    const name = emojis.get(emoji[1])?.name ?? url.searchParams.get("name") ?? "FakeNitroEmoji";
                    const animated = emoji[2] === "gif" || url.searchParams.get("animated") === "true";
                    return `<${animated ? "a" : ""}:${name}:${emoji[1]}>`;
                }
                const sticker = target.match(STICKER_LINK);
                if (transformStickers && sticker) {
                    urls.add(target);
                    stickers.push({ id: sticker[1], name: url.searchParams.get("name") ?? "FakeNitroSticker", format_type: 1 });
                    return "";
                }
                return whole;
            });
            if (!urls.size) return;
            const embeds = (message.embeds ?? []).filter(embed => !urls.has(embed.url ?? embed.image?.url ?? embed.thumbnail?.url));
            return { ...message, content: content.trim(), embeds, sticker_items: [...(message.sticker_items ?? []), ...stickers] };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", transform);
        ctx.gateway.intercept("MESSAGE_UPDATE", transform);
    }
});
