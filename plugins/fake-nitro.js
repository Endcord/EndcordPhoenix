// Discord is told your account has Nitro, so its pickers and stream settings open up. Emojis and stickers you can't
// really use go out as links that Endcord users see as emojis and stickers again. Fake stickers are sent as links (or
// stripped from sticker_ids) because Discord's sticker field accepts only real stickers.

const SIZES = [32, 48, 64, 96, 128, 160, 256, 512];
const STICKER_SIZES = [32, 64, 128, 160, 256, 512];
const EMOJI_LINK = /\/emojis\/(\d+?)\.(png|webp|gif)/;
const STICKER_LINK = /\/stickers\/(\d+?)\./;
const MASKED = /^\[.+?\]\((https?:\/\/.+?)\)$/;

const ADMINISTRATOR = 1n << 3n;
const EMBED_LINKS = 1n << 14n;
const USE_EXTERNAL_STICKERS = 1n << 19n;

const wordBoundary = (text, offset) => (!text[offset] || /\s/.test(text[offset]) ? "" : " ");

export default definePlugin({
    apiVersion: 2,
    name: "Fake Nitro",
    description: "Send emoji and stickers as links and unlock stream quality options.",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "messages",
    tags: ["popular", "Emotes", "Customization"],
    permissions: ["gateway-read", "gateway-write", "requests", "users", "ui-actions"],
    // Users and profiles Discord has already loaded only change after a restart
    restartNeeded: true,
    warning: "Faking Nitro and sending emojis as links go against Discord's terms",
    settings: {
        enableEmojiBypass: { type: "boolean", default: true, description: "Send emojis you can't use as image links" },
        emojiSize: { type: "select", default: 48, description: "Emoji size when sending", options: SIZES.map(size => ({ label: String(size), value: size })) },
        enableStickerBypass: { type: "boolean", default: true, description: "Send stickers you can't use as image links" },
        stickerSize: { type: "select", default: 160, description: "Sticker size when sending", options: STICKER_SIZES.map(size => ({ label: String(size), value: size })) },
        transformEmojis: { type: "boolean", default: true, description: "Show received fake emojis as real ones" },
        transformStickers: { type: "boolean", default: true, description: "Show received fake stickers as real ones" },
        transformCompoundSentence: {
            type: "boolean",
            default: false,
            description: "Also show them as real ones in messages with other text"
        },
        enableStreamQualityBypass: { type: "boolean", default: true, description: "Stream in Nitro quality" },
        useHyperLinks: { type: "boolean", default: true, description: "Send fake emojis as masked links" },
        hyperLinkText: { type: "string", default: "{{NAME}}", description: "Link text, where {{NAME}} is the emoji's name" },
        disableEmbedPermissionCheck: {
            type: "boolean",
            default: false,
            description: "Don't warn when you can't embed links in the channel"
        }
    },
    start(ctx) {
        // emoji/sticker id -> metadata, channel id -> guild id, guild id -> roles and our roles
        const emojis = new Map();
        const stickers = new Map();
        const channelGuild = new Map();
        const channelOverwrites = new Map();
        const channelParents = new Map();
        const guilds = new Map();
        let lastEmbedNotice = 0;

        const realPremium = () => Number(ctx.discord.me()?.premium_type ?? 0);
        const parsePermissions = text => {
            try {
                return BigInt(text ?? 0);
            } catch {
                return 0n;
            }
        };
        const meId = () => ctx.discord.me()?.id ?? null;

        const learnChannel = (channel, fallbackGuild) => {
            const id = String(channel?.id ?? "");
            if (!id) return;
            const guildId = String(channel?.guild_id ?? fallbackGuild ?? channelGuild.get(id) ?? "");
            if (guildId) channelGuild.set(id, guildId);
            if (channel?.parent_id) channelParents.set(id, String(channel.parent_id));
            if (Array.isArray(channel?.permission_overwrites)) channelOverwrites.set(id, channel.permission_overwrites);
        };

        const learnStickers = (guildId, list) => {
            for (const [id, known] of stickers) {
                if (known.guildId === guildId) stickers.delete(id);
            }
            for (const sticker of list ?? []) {
                stickers.set(String(sticker.id), {
                    guildId: String(sticker.guild_id ?? guildId),
                    name: sticker.name,
                    formatType: Number(sticker.format_type ?? 1),
                    available: sticker.available !== false,
                    pack: sticker.pack_id != null
                });
            }
        };

        const learnGuild = guild => {
            const guildId = String(guild.id);
            const known = guilds.get(guildId) ?? { roles: new Map(), selfRoles: new Set(), ownerId: null };
            if (guild.owner_id != null) known.ownerId = String(guild.owner_id);
            if (Array.isArray(guild.roles)) {
                known.roles = new Map(guild.roles.map(role => [String(role.id), parsePermissions(role.permissions)]));
            }
            if (Array.isArray(guild.members)) {
                const me = meId();
                const self = guild.members.find(member => member?.user?.id === me);
                if (self) known.selfRoles = new Set((self.roles ?? []).map(String));
            }
            guilds.set(guildId, known);
            for (const emoji of guild.emojis ?? []) {
                emojis.set(String(emoji.id), { guildId, animated: Boolean(emoji.animated), available: emoji.available !== false, name: emoji.name });
            }
            if (Array.isArray(guild.stickers)) learnStickers(guildId, guild.stickers);
            for (const channel of [...(guild.channels ?? []), ...(guild.threads ?? [])]) learnChannel(channel, guildId);
        };

        ctx.gateway.on("READY", ready => (ready.guilds ?? []).forEach(guild => guild && !guild.unavailable && learnGuild(guild)));
        ctx.gateway.on("GUILD_CREATE", learnGuild);
        ctx.gateway.on("GUILD_EMOJIS_UPDATE", update => {
            for (const emoji of update.emojis ?? []) {
                emojis.set(String(emoji.id), {
                    guildId: String(update.guild_id),
                    animated: Boolean(emoji.animated),
                    available: emoji.available !== false,
                    name: emoji.name
                });
            }
        });
        ctx.gateway.on("GUILD_STICKERS_UPDATE", update => learnStickers(String(update.guild_id), update.stickers));
        ctx.gateway.on("CHANNEL_CREATE", channel => learnChannel(channel));
        ctx.gateway.on("CHANNEL_UPDATE", channel => learnChannel(channel));
        ctx.gateway.on("THREAD_CREATE", channel => learnChannel(channel));
        ctx.gateway.on("THREAD_UPDATE", channel => learnChannel(channel));
        ctx.gateway.on("THREAD_LIST_SYNC", sync => (sync.threads ?? []).forEach(channel => learnChannel(channel, sync.guild_id)));
        ctx.gateway.on("GUILD_ROLE_CREATE", event => {
            const guild = guilds.get(String(event.guild_id));
            if (guild && event.role) guild.roles.set(String(event.role.id), parsePermissions(event.role.permissions));
        });
        ctx.gateway.on("GUILD_ROLE_UPDATE", event => {
            const guild = guilds.get(String(event.guild_id));
            if (guild && event.role) guild.roles.set(String(event.role.id), parsePermissions(event.role.permissions));
        });
        ctx.gateway.on("GUILD_ROLE_DELETE", event => {
            const guild = guilds.get(String(event.guild_id));
            if (!guild) return;
            const roleId = String(event.role_id);
            guild.roles.delete(roleId);
            guild.selfRoles.delete(roleId);
        });
        ctx.gateway.on("GUILD_MEMBER_UPDATE", event => {
            const guild = guilds.get(String(event.guild_id));
            if (guild && event.user?.id === meId()) guild.selfRoles = new Set((event.roles ?? []).map(String));
        });

        const hasPermission = (channelId, bit) => {
            const me = meId();
            const guildId = channelGuild.get(channelId);
            const guild = guildId && guilds.get(guildId);
            // Private channels and guilds we don't know yet are left to Discord.
            if (!me || !guild || !guild.roles.has(guildId)) return true;
            if (guild.ownerId === me) return true;
            let permissions = guild.roles.get(guildId) ?? 0n;
            for (const role of guild.selfRoles) permissions |= guild.roles.get(role) ?? 0n;
            if ((permissions & ADMINISTRATOR) === ADMINISTRATOR) return true;
            const overwrites = channelOverwrites.get(channelId) ?? channelOverwrites.get(channelParents.get(channelId)) ?? [];
            const apply = (next, overwrite) => {
                if (!overwrite) return next;
                return (next & ~parsePermissions(overwrite.deny)) | parsePermissions(overwrite.allow);
            };
            permissions = apply(permissions, overwrites.find(overwrite => String(overwrite.id) === guildId));
            let allow = 0n;
            let deny = 0n;
            for (const overwrite of overwrites) {
                if (Number(overwrite.type) === 0 && guild.selfRoles.has(String(overwrite.id))) {
                    allow |= parsePermissions(overwrite.allow);
                    deny |= parsePermissions(overwrite.deny);
                }
            }
            permissions = (permissions & ~deny) | allow;
            permissions = apply(permissions, overwrites.find(overwrite => String(overwrite.id) === me && Number(overwrite.type) === 1));
            return (permissions & bit) === bit;
        };

        // Discord's pickers and stream settings look at your Nitro
        let nitro = null;
        const followNitro = () => {
            const wanted =
                (ctx.settings.enableEmojiBypass || ctx.settings.enableStickerBypass || ctx.settings.enableStreamQualityBypass) &&
                realPremium() < 2;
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
        const canUseSticker = (sticker, guildId, channelId) => {
            if (!sticker) return true;
            if (!sticker.available) return false;
            if (sticker.pack) return true;
            if (realPremium() > 1 && hasPermission(channelId, USE_EXTERNAL_STICKERS)) return true;
            return sticker.guildId === guildId;
        };
        const link = (id, name, animated, text, offset, emojiText) => {
            const size = ctx.settings.emojiSize;
            const url = `https://cdn.discordapp.com/emojis/${id}.${animated ? "gif" : "webp"}?size=${size}&name=${encodeURIComponent(name)}&lossless=true`;
            const label = ctx.settings.hyperLinkText.replaceAll("{{NAME}}", name);
            const shown = ctx.settings.useHyperLinks ? `[${label}](${url})` : url;
            return `${wordBoundary(text, offset - 1)}${shown}${wordBoundary(text, offset + emojiText.length)}`;
        };
        const stickerLink = sticker => {
            const extension = sticker.formatType === 4 ? "gif" : "png";
            const url = `https://media.discordapp.net/stickers/${sticker.id}.${extension}?size=${ctx.settings.stickerSize}&name=${encodeURIComponent(sticker.name)}&lossless=true`;
            const label = ctx.settings.hyperLinkText.replaceAll("{{NAME}}", sticker.name);
            return ctx.settings.useHyperLinks ? `[${label}](${url})` : url;
        };
        const noticeEmbed = channelId => {
            if (ctx.settings.disableEmbedPermissionCheck || hasPermission(channelId, EMBED_LINKS)) return;
            const now = Date.now();
            if (now - lastEmbedNotice < 5000) return;
            lastEmbedNotice = now;
            ctx.ui.toast("You can't embed links in this channel, so your fake emojis and stickers will show as links.");
        };

        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, request => {
            if (typeof request.body?.content !== "string") return;
            const channelId = request.path.split("/")[2];
            const guildId = channelGuild.get(channelId);
            const original = request.body.content;
            let content = original;
            let stickerIds = Array.isArray(request.body.sticker_ids) ? request.body.sticker_ids.map(String) : null;
            let bypass = false;
            if (ctx.settings.enableStickerBypass && stickerIds?.length) {
                const kept = [];
                for (const id of stickerIds) {
                    const sticker = stickers.get(id);
                    if (canUseSticker(sticker, guildId, channelId)) {
                        kept.push(id);
                        continue;
                    }
                    const edge = !content || /\s$/.test(content) ? "" : " ";
                    content += `${edge}${stickerLink({ id, ...sticker })}`;
                    bypass = true;
                }
                if (kept.length !== stickerIds.length) stickerIds = kept;
            }
            if (ctx.settings.enableEmojiBypass) {
                content = content.replace(/(?<!\\)<(a)?:(\w+):(\d+)>/gi, (emojiText, animated, name, id, offset, text) => {
                    const emoji = emojis.get(id);
                    if (emoji && canUseEmote(emoji, guildId)) return emojiText;
                    bypass = true;
                    return link(id, name || emoji?.name || "emoji", Boolean(animated), text, offset, emojiText);
                });
            }
            if (bypass) noticeEmbed(channelId);
            const changedContent = content !== original;
            const changedStickers = stickerIds !== null && Array.isArray(request.body.sticker_ids) && stickerIds.join() !== request.body.sticker_ids.map(String).join();
            if (!changedContent && !changedStickers) return;
            const body = { ...request.body };
            if (changedContent) body.content = content;
            if (changedStickers) body.sticker_ids = stickerIds;
            return { ...request, body };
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
                    const format = url.pathname.toLowerCase().endsWith(".gif") ? 4 : 1;
                    stickers.push({ id: sticker[1], name: url.searchParams.get("name") ?? "FakeNitroSticker", format_type: format });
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
