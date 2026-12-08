// CustomProfile: Endcord's CustomProfile on Phoenix. Your profile as you set it here: names, bio, pronouns, colours,
// badges (Discord's own, Nitro and boost levels, the old-name badge), a decoration and a profile effect. Other Endcord
// users' profiles are read from the profiles channel on the Endcord server, as Endcord does, and shown the same way.
//
// How it shows on Phoenix: every user object Discord receives (messages, members, the member list, READY) carries the
// names, colour and decoration (ui.overrideUser), and the profile Discord opens (GET /users/:id/profile) carries the
// bio, pronouns, colours, badges and effect (http.onResponse).
//
// Sharing: "Copy share message" puts your profile on the clipboard in Endcord's format (a line people read, the data in
// a spoiler); paste it in the profiles channel and every Endcord user sees it, Endcord's Electron version included.
// Profiles posted while Discord is open are read as they arrive and kept; Phoenix doesn't let Endcord read the
// channel's history yet. Pictures (avatar and banner) are links to images on Discord's CDN, as Endcord shares them:
// Phoenix gets a stand-in hash for each (ui.image) and loads the picture where it would load the real one.

const PROFILES_GUILD_ID = "1543323763695820942";
const PROFILES_CHANNEL_ID = "1575191153672986694";
const LEGACY_PREFIX = "ecp1 ";
const DATA_LINE = /\n-# \|\|ecp2 (\{[^\n]*\})\|\|$/;
const MAX_CONTENT = 2000;

// Discord's badge flags and their icons (badge-icons/<hash>.png)
const FLAG = {
    STAFF: 1, PARTNER: 2, HYPESQUAD: 4, BUG_HUNTER_1: 8, BRAVERY: 64, BRILLIANCE: 128, BALANCE: 256, EARLY_SUPPORTER: 512,
    BUG_HUNTER_2: 16384, DEV_VERIFIED: 131072, MOD_ALUMNI: 262144, ACTIVE_DEVELOPER: 4194304
};
const BADGE_BITS = Object.values(FLAG).reduce((bits, flag) => bits | flag, 0);
const BADGES = [
    { key: "staff", flag: FLAG.STAFF, id: "staff", label: "Discord Staff", icon: "5e74e9b61934fc1f67c65515d1f7e60d" },
    { key: "partner", flag: FLAG.PARTNER, id: "partner", label: "Partnered Server Owner", icon: "3f9748e53446a137a052f3454e2de41e" },
    { key: "modAlumni", flag: FLAG.MOD_ALUMNI, id: "certified_moderator", label: "Moderator Programs Alumni", icon: "fee1624003e2fee35cb398e125dc479b" },
    { key: "hypesquad", flag: FLAG.HYPESQUAD, id: "hypesquad", label: "HypeSquad Events", icon: "bf01d1073931f921909045f3a39fd264" },
    { key: "bravery", flag: FLAG.BRAVERY, id: "hypesquad_house_1", label: "HypeSquad Bravery", icon: "8a88d63823d8a71cd5e390baa45efa02" },
    { key: "brilliance", flag: FLAG.BRILLIANCE, id: "hypesquad_house_2", label: "HypeSquad Brilliance", icon: "011940fd013da3f7fb926e4a1cd2e618" },
    { key: "balance", flag: FLAG.BALANCE, id: "hypesquad_house_3", label: "HypeSquad Balance", icon: "3aa41de486fa12454c3761e8e223442e" },
    { key: "earlySupporter", flag: FLAG.EARLY_SUPPORTER, id: "early_supporter", label: "Early Supporter", icon: "7060786766c9c840eb3019e725d2b358" },
    { key: "bugHunter2", flag: FLAG.BUG_HUNTER_2, id: "bug_hunter_level_2", label: "Bug Hunter Level 2", icon: "848f79194d4be5ff5f81505cbd0ce1e6" },
    { key: "bugHunter1", flag: FLAG.BUG_HUNTER_1, id: "bug_hunter_level_1", label: "Bug Hunter Level 1", icon: "2717692c7dca7289b35297368a940dd0" },
    { key: "devVerified", flag: FLAG.DEV_VERIFIED, id: "verified_developer", label: "Early Verified Bot Developer", icon: "6df5892e0f35b051f8b61eace34f4967" },
    { key: "activeDeveloper", flag: FLAG.ACTIVE_DEVELOPER, id: "active_developer", label: "Active Developer", icon: "6bdc42827a38498929a4920da12695d9" }
];
// Discord's order: Staff, Nitro, Partner, Moderator Alumni, HypeSquad, houses, Early Supporter, boosting, Bug Hunters,
// verified developer, Active Developer, then the special ones
const ORDER_BEFORE_NITRO = ["staff"];
const ORDER_BEFORE_BOOST = ["partner", "modAlumni", "hypesquad", "bravery", "brilliance", "balance", "earlySupporter"];
const ORDER_AFTER_BOOST = ["bugHunter2", "bugHunter1", "devVerified", "activeDeveloper"];
const SPECIAL = {
    oldname: { id: "legacy_username", label: "Old username", icon: "6de6d34650760ba5551a79732e98ed60" },
    quest: { id: "quest_completed", label: "Completed a quest", icon: "7d9ae358c8c5e118768335dbe68b4fb8" },
    meadow: { id: "april_fools_2026", label: "Last Meadow Online", icon: "ca105ad9cfc8580c765101d17bbb2323" },
    orbs: { id: "orb_profile_badge", label: "Orbs — Apprentice", icon: "83d8a1eb09a8d64e59233eec5d4d5c2d" }
};
const NITRO_LEVELS = [
    ["Nitro (0 months)", "2ba85e8026a8614b640c2837bcdfe21b", 0], ["Bronze (1 month)", "4f33c4a9c64ce221936bd256c356f91f", 1],
    ["Silver (3 months)", "4514fab914bdbfb4ad2fa23df76121a6", 3], ["Gold (6 months)", "2895086c18d5531d499862e41d1155a6", 6],
    ["Platinum (12 months)", "0334688279c8359120922938dcb1d6f8", 12], ["Diamond (24 months)", "0d61871f72bb9a33a7ae568c1fb4f20a", 24],
    ["Emerald (36 months)", "11e2d339068b55d3a506cff34d3780f3", 36], ["Ruby (60 months)", "cd5e2cfd9d7f27a8cdcd3e8a8d5dc9f4", 60],
    ["Opal (72 months)", "5b154df19c53dce2af92c9b61e6be5e2", 72]
];
const BOOST_LEVELS = [
    ["1 Month", "51040c70d4f20a921ad6674ff86fc95c"], ["2 Months", "0e4080d1d333bc7ad29ef6528b6f2fb7"], ["3 Months", "72bed924410c304dbe3d00a6e593ff59"],
    ["6 Months", "df199d2050d3ed4ebf84d64ae83989f8"], ["9 Months", "996b3e870e8a22ce519b3a50e6bdd52f"], ["12 Months", "991c9f39ee33d7537d9f408c3e53141e"],
    ["15 Months", "cb3ae83c15e970e8f3d410bc62cb8b99"], ["18 Months", "7142225d31238f6387d9f09efaa02759"], ["24 Months", "ec92202290b48d0879b7413d2dde3bab"]
];

// What a shared profile may hold, as Endcord checks it
const DISCORD_CDN = /^https:\/\/(?:cdn\.discordapp\.com|media\.discordapp\.net)\/[\w\-./?=&%]{1,600}$/;
const TOKEN = /^[\w.-]{1,80}$/;
const SNOWFLAKE = /^\d{1,25}$/;
const UNPRINTABLE = /[\u0000-\u001F\u007F-\u009F\u200B\u200C\u200E\u200F\u2028-\u202E\u2060-\u2064\u2066-\u206F\uFEFF]/g;
const UNPRINTABLE_IN_BIO = /[\u0000-\u0009\u000B-\u001F\u007F-\u009F\u200B\u200C\u200E\u200F\u2028-\u202E\u2060-\u2064\u2066-\u206F\uFEFF]/g;
const text = (value, max, unprintable = UNPRINTABLE) => {
    if (typeof value !== "string" || value.length > max) return undefined;
    const clean = value.replace(unprintable, "");
    return clean.trim() ? clean : undefined;
};
const int = (value, min, max) => (Number.isInteger(value) && value >= min && value <= max ? value : undefined);
const matching = (value, pattern) => (typeof value === "string" && pattern.test(value) ? value : undefined);
const day = value => {
    const date = matching(value, /^\d{4}-\d{2}-\d{2}$/);
    const time = date ? new Date(`${date}T12:00:00Z`) : null;
    return time && !Number.isNaN(time.getTime()) && time.toISOString().startsWith(date) ? date : undefined;
};

/** Keeps only what a shared profile may set, each of the right type and size (Endcord's sanitizeShared) */
function sanitizeShared(raw) {
    if (!raw || typeof raw !== "object" || Array.isArray(raw)) return null;
    const out = {};
    const set = (key, value) => {
        if (value !== undefined) out[key] = value;
    };
    set("username", text(raw.username, 32));
    set("globalName", text(raw.globalName, 32));
    set("bio", text(raw.bio, 400, UNPRINTABLE_IN_BIO));
    set("pronouns", text(raw.pronouns, 40));
    set("oldName", text(raw.oldName, 32));
    set("avatar", matching(raw.avatar, DISCORD_CDN));
    set("banner", matching(raw.banner, DISCORD_CDN));
    set("accentColor", int(raw.accentColor, 0, 0xffffff));
    set("accentColor2", int(raw.accentColor2, 0, 0xffffff));
    const flags = int(raw.badgeFlags, 0, 2 ** 31 - 1);
    if (flags !== undefined && (flags & BADGE_BITS) !== 0) out.badgeFlags = flags & BADGE_BITS;
    set("nitroLevel", int(raw.nitroLevel, 0, 20));
    set("nitroSince", matching(raw.nitroSince, /^\d{4}-\d{2}-\d{2}$/));
    set("createdAt", day(raw.createdAt));
    set("boostMonths", int(raw.boostMonths, 0, 30));
    if (typeof raw.nitro === "boolean") out.nitro = raw.nitro;
    set("decorationAsset", matching(raw.decorationAsset, TOKEN));
    set("profileEffectId", matching(raw.profileEffectId, SNOWFLAKE));
    set("profileFrameId", matching(raw.profileFrameId, SNOWFLAKE));
    if (Array.isArray(raw.customBadgeIds) && raw.customBadgeIds.length <= 40) {
        const known = id => typeof id === "string" && (Object.hasOwn(SPECIAL, id) || BADGES.some(badge => String(badge.flag) === id) || id.startsWith("gift_"));
        const ids = [...new Set(raw.customBadgeIds.filter(known))];
        if (ids.length) out.customBadgeIds = ids;
    }
    return Object.keys(out).length ? out : null;
}

/** A profile message's text and pictures, as the profile it describes, or null when it isn't one */
function readProfileMessage(content, attachments = []) {
    const json = content.startsWith(LEGACY_PREFIX) ? content.slice(LEGACY_PREFIX.length) : DATA_LINE.exec(content)?.[1];
    if (json === undefined) return null;
    let raw;
    try {
        raw = JSON.parse(json);
    } catch {
        return null;
    }
    if (!raw || typeof raw !== "object") return null;
    for (const key of ["avatar", "banner"]) {
        const ref = raw[key];
        if (typeof ref === "string" && ref.startsWith("att:")) raw[key] = attachments.find(file => file.filename === ref.slice(4))?.url;
    }
    return sanitizeShared(raw);
}

const plain = value => value.replace(UNPRINTABLE, "").replace(/[\\*_~|`>#\-[\]()<:@]/g, "\\$&");
function summary(shared) {
    const parts = [];
    const name = shared.globalName?.trim() || shared.username?.trim();
    if (name) parts.push(`**${plain(name)}**`);
    if (shared.globalName?.trim() && shared.username?.trim() && shared.username !== shared.globalName) parts.push(`\\@${plain(shared.username)}`);
    if (shared.nitro) parts.push("Nitro");
    if (shared.boostMonths) parts.push(`Boosting ${shared.boostMonths} month${shared.boostMonths === 1 ? "" : "s"}`);
    let badges = shared.customBadgeIds?.length ?? 0;
    for (let flags = (shared.badgeFlags ?? 0) & BADGE_BITS; flags; flags &= flags - 1) badges++;
    if (badges) parts.push(`${badges} badge${badges === 1 ? "" : "s"}`);
    for (const [key, label] of [["avatar", "Avatar"], ["banner", "Banner"], ["decorationAsset", "Decoration"], ["profileEffectId", "Effect"], ["bio", "Bio"]]) if (shared[key]) parts.push(label);
    return parts.join(" · ") || "Endcord profile";
}
const hidden = shared => JSON.stringify(shared).replace(/[|`<]/g, char => `\\u${char.charCodeAt(0).toString(16).padStart(4, "0")}`);
/** Endcord's share message: a line people read, then the data in a spoiler; too long, the bio is shortened, then left out */
function writeProfileMessage(data) {
    const shared = { ...data };
    const compose = () => `${summary(shared)}\n-# ||ecp2 ${hidden(shared)}||`;
    let content = compose();
    if (content.length > MAX_CONTENT && typeof shared.bio === "string") {
        shared.bio = shared.bio.slice(0, Math.max(0, shared.bio.length - (content.length - MAX_CONTENT) - 1));
        content = compose();
    }
    if (content.length > MAX_CONTENT) {
        delete shared.bio;
        content = compose();
    }
    return { content, fits: content.length <= MAX_CONTENT };
}

const color = value => {
    const match = /^#?([0-9a-f]{6})$/i.exec(String(value ?? "").trim());
    return match ? parseInt(match[1], 16) : undefined;
};

const NITRO_OPTIONS = [{ label: "None", value: -1 }, ...NITRO_LEVELS.map(([label], index) => ({ label, value: index }))];
const BOOST_OPTIONS = [{ label: "None", value: -1 }, ...BOOST_LEVELS.map(([label], index) => ({ label, value: index }))];

export default definePlugin({
    name: "CustomProfile",
    description: "Visually customize your Discord profile (username, PFP, banner, badges, bio...). Other Endcord users see it too.",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "social",
    tags: ["popular", "Customisation", "Appearance"],
    settings: {
        isEnabled: { type: "boolean", default: true, description: "Show my custom profile" },
        showOthers: { type: "boolean", default: true, description: "Show the profiles other Endcord users made with CustomProfile" },
        username: { type: "string", default: "", description: "Username" },
        globalName: { type: "string", default: "", description: "Display name" },
        avatar: { type: "string", default: "", description: "Profile picture (a link to an image on cdn.discordapp.com)" },
        banner: { type: "string", default: "", description: "Banner (a link to an image on cdn.discordapp.com)" },
        bio: { type: "string", default: "", description: "About me" },
        pronouns: { type: "string", default: "", description: "Pronouns" },
        oldName: { type: "string", default: "", description: "Old username (shows the old-name badge)" },
        accentColor: { type: "string", default: "", description: "Banner colour (#rrggbb)" },
        accentColor2: { type: "string", default: "", description: "Second profile colour (#rrggbb)" },
        nitroLevel: { type: "select", default: -1, description: "Nitro badge", options: NITRO_OPTIONS },
        boostLevel: { type: "select", default: -1, description: "Server boost badge", options: BOOST_OPTIONS },
        ...Object.fromEntries(BADGES.map(badge => [badge.key, { type: "boolean", default: false, description: badge.label }])),
        quest: { type: "boolean", default: false, description: "Completed a quest" },
        orbs: { type: "boolean", default: false, description: "Orbs — Apprentice" },
        meadow: { type: "boolean", default: false, description: "Last Meadow Online" },
        decorationAsset: { type: "string", default: "", description: "Avatar decoration (its asset id)" },
        profileEffectId: { type: "string", default: "", description: "Profile effect (its id)" }
    },
    actions: {
        share: { label: "Copy share message", description: "Puts your profile on the clipboard in Endcord's format, to paste in the profiles channel" }
    },
    start(ctx) {
        // Other Endcord users' profiles: user id -> { m: message id, d: data }
        const cache = ctx.storage.get("shared") ?? { profiles: {} };
        const applied = new Map();

        // The profile as Endcord's data model holds it, from the settings
        const mine = () => {
            const s = ctx.settings;
            const data = {};
            for (const key of ["username", "globalName", "bio", "pronouns", "oldName", "decorationAsset", "profileEffectId"]) {
                const value = String(s[key] ?? "").trim();
                if (value) data[key] = value;
            }
            for (const key of ["avatar", "banner"]) {
                const link = matching(String(s[key] ?? "").trim(), DISCORD_CDN);
                if (link) data[key] = link;
            }
            const accent = color(s.accentColor);
            if (accent !== undefined) data.accentColor = accent;
            const accent2 = color(s.accentColor2);
            if (accent2 !== undefined) data.accentColor2 = accent2;
            const flags = BADGES.reduce((bits, badge) => (s[badge.key] ? bits | badge.flag : bits), 0);
            if (flags) data.badgeFlags = flags;
            if (s.nitroLevel >= 0) {
                data.nitroLevel = s.nitroLevel;
                data.nitro = true;
            }
            if (s.boostLevel >= 0) data.boostMonths = s.boostLevel;
            const special = ["quest", "orbs", "meadow"].filter(key => s[key]);
            if (data.oldName) special.unshift("oldname");
            if (special.length) data.customBadgeIds = special;
            return data;
        };

        // The fields a user object carries
        const userFields = data => {
            const fields = {};
            if (data.username) fields.username = data.username;
            if (data.globalName) fields.global_name = data.globalName;
            // Pictures by their stand-in hashes: Phoenix builds its address around one, and the picture loads instead
            const avatar = data.avatar && ctx.ui.image(data.avatar);
            if (avatar) fields.avatar = avatar;
            const banner = data.banner && ctx.ui.image(data.banner);
            if (banner) fields.banner = banner;
            if (data.accentColor !== undefined) fields.accent_color = data.accentColor;
            if (data.badgeFlags) fields.public_flags = data.badgeFlags;
            if (data.decorationAsset) fields.avatar_decoration_data = { asset: data.decorationAsset, sku_id: null };
            if (data.nitro) fields.premium_type = 2;
            return fields;
        };

        const badge = (id, description, icon) => ({ id, description, icon, link: "https://discord.com" });
        const badgesOf = data => {
            const out = [];
            const flags = data.badgeFlags ?? 0;
            const flagBadge = key => {
                const found = BADGES.find(entry => entry.key === key);
                if (found && flags & found.flag) out.push(badge(found.id, found.label, found.icon));
            };
            ORDER_BEFORE_NITRO.forEach(flagBadge);
            if (data.nitroLevel !== undefined && NITRO_LEVELS[data.nitroLevel]) {
                const [label, icon] = NITRO_LEVELS[data.nitroLevel];
                out.push(badge("premium", label, icon));
            }
            ORDER_BEFORE_BOOST.forEach(flagBadge);
            if (data.boostMonths !== undefined && BOOST_LEVELS[data.boostMonths]) {
                const [label, icon] = BOOST_LEVELS[data.boostMonths];
                out.push(badge(`guild_booster_lvl${data.boostMonths + 1}`, `Server Boost - ${label}`, icon));
            }
            ORDER_AFTER_BOOST.forEach(flagBadge);
            for (const id of data.customBadgeIds ?? []) {
                const special = SPECIAL[id];
                if (!special) continue;
                const description = id === "oldname" && data.oldName ? `Originally known as ${data.oldName}` : special.label;
                out.push(badge(special.id, description, special.icon));
            }
            return out;
        };

        const me = () => ctx.discord.me()?.id ?? null;
        const profileFor = userId => {
            if (!userId) return null;
            if (userId === me()) return ctx.settings.isEnabled ? mine() : null;
            return ctx.settings.showOthers ? (cache.profiles[userId]?.d ?? null) : null;
        };

        // Lays every known profile over its user; called again whenever one changes
        const sync = () => {
            for (const dispose of applied.values()) dispose();
            applied.clear();
            const wanted = [];
            if (ctx.settings.isEnabled) wanted.push(["@me", mine()]);
            if (ctx.settings.showOthers) {
                for (const [userId, entry] of Object.entries(cache.profiles)) if (userId !== me()) wanted.push([userId, entry.d]);
            }
            for (const [userId, data] of wanted) {
                const fields = userFields(data);
                if (Object.keys(fields).length) applied.set(userId, ctx.ui.overrideUser(userId, fields));
            }
        };
        sync();
        ctx.onSettingsChange(sync);
        ctx.gateway.on("READY", sync);

        // The profile Discord opens
        ctx.http.onResponse({ method: "GET", path: "/users/:id/profile" }, response => {
            const body = response.body;
            const userId = body?.user?.id;
            const data = profileFor(userId);
            if (!data) return;
            const profile = { ...(body.user_profile ?? {}) };
            const banner = data.banner && ctx.ui.image(data.banner);
            if (banner) profile.banner = banner;
            if (data.bio) profile.bio = data.bio;
            if (data.pronouns) profile.pronouns = data.pronouns;
            if (data.accentColor !== undefined) profile.accent_color = data.accentColor;
            if (data.accentColor !== undefined && data.accentColor2 !== undefined) profile.theme_colors = [data.accentColor, data.accentColor2];
            if (data.profileEffectId) profile.profile_effect = { id: data.profileEffectId, expires_at: null };
            const custom = badgesOf(data);
            const ids = new Set(custom.map(entry => entry.id));
            const changed = { ...body, user_profile: profile, badges: [...custom, ...(body.badges ?? []).filter(entry => !ids.has(entry.id))] };
            if (data.oldName) changed.legacy_username = data.oldName;
            if (data.nitro) {
                changed.premium_type = 2;
                const months = NITRO_LEVELS[data.nitroLevel]?.[2] ?? 0;
                changed.premium_since ??= data.nitroSince ? `${data.nitroSince}T12:00:00+00:00` : new Date(Date.now() - months * 30.44 * 86400000).toISOString();
            }
            if (data.boostMonths !== undefined && !body.premium_guild_since) {
                changed.premium_guild_since = new Date(Date.now() - [1, 2, 3, 6, 9, 12, 15, 18, 24][data.boostMonths] * 30.44 * 86400000).toISOString();
            }
            return { body: changed };
        });

        // The profiles channel: profiles posted, changed and taken down while Discord is open
        const save = () => ctx.storage.set("shared", cache);
        const newer = (a, b) => (a.length !== b.length ? a.length > b.length : a > b);
        const take = message => {
            if (message?.channel_id !== PROFILES_CHANNEL_ID || !message.author?.id || typeof message.content !== "string") return;
            const author = message.author.id;
            const current = cache.profiles[author];
            if (current && !newer(message.id, current.m)) return;
            const data = readProfileMessage(message.content, message.attachments ?? []);
            if (!data) return;
            cache.profiles[author] = { m: message.id, d: data };
            save();
            sync();
        };
        ctx.gateway.on("MESSAGE_CREATE", take);
        ctx.gateway.on("MESSAGE_UPDATE", take);
        ctx.gateway.on("MESSAGE_DELETE", deletion => {
            if (deletion.channel_id !== PROFILES_CHANNEL_ID) return;
            for (const [author, entry] of Object.entries(cache.profiles)) {
                if (entry.m !== deletion.id) continue;
                delete cache.profiles[author];
                save();
                sync();
                return;
            }
        });

        ctx.ui.onAction("share", () => {
            const { content, fits } = writeProfileMessage(mine());
            if (!fits) {
                ctx.ui.toast("Your profile is too long to share, even without the bio.");
                return;
            }
            ctx.ui.copy(content);
            ctx.ui.toast(`Copied. Paste it in the profiles channel on the Endcord server (discord.gg/endcord, server ${PROFILES_GUILD_ID}).`);
        });
    }
});
