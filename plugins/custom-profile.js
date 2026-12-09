// CustomProfile: Endcord's CustomProfile on Phoenix, with its logic: the same profile data, the same badges in Discord's
// order, the same rules for when a profile looks like Nitro, and the same sharing format, so profiles go both ways
// between Phoenix and Endcord's Electron version.
//
// Editing: the "Custom Profile" row (a pencil) in Endcord's settings group holds the editor, laid out by section: names,
// pictures, colours (with colours to pick), account, badges (each with its icon) and collectibles. Its "Open Custom
// Profile" button is in the plugin's settings, as in Endcord.
//
// How it shows on Phoenix: every user object Discord receives (messages, members, READY) carries the names, pictures
// and decoration (ui.overrideUser), and the profile Discord opens (GET /users/:id/profile) carries the bio, pronouns,
// colours, badges and effect (http.onResponse). With custom badges set, they replace the account's own Discord badges,
// as in Endcord; badges other plugins add (GlobalBadges) stay.
//
// Sharing works as in Endcord: one message in the profiles channel of the Endcord server holds a profile, and every
// Endcord user reads it. Phoenix gives plugins no way to post a message or read a channel's history themselves, so:
// - your profile is shared by sending it yourself: "Share" copies the message (paste it in #profiles), or type
//   /shareprofile in #profiles; Endcord reminds you when your profile changed since you last shared it, and warns once
//   when you aren't in the Endcord server (the profiles are only seen through it);
// - other people's profiles are read as Discord delivers the channel's messages (while it does) and kept, so each one
//   seen once stays until its owner changes or deletes it.

const PROFILES_GUILD_ID = "1543323763695820942";
const PROFILES_CHANNEL_ID = "1575191153672986694";
const PROFILES_INVITE = "https://discord.gg/endcord";
const LEGACY_PREFIX = "ecp1 ";
const DATA_LINE = /\n-# \|\|ecp2 (\{[^\n]*\})\|\|$/;
const MAX_CONTENT = 2000;
/** How long after the last edit the "share it" reminder waits */
const REMIND_AFTER = 10_000;
/** How long after Discord connects the first check waits (the server list arrives a moment later) */
const FIRST_CHECK = 20_000;

// ---- Badges, as Endcord has them -------------------------------------------------------------------------------------

const FLAG = {
    STAFF: 1, PARTNER: 2, HYPESQUAD: 4, BUG_HUNTER_1: 8, BRAVERY: 64, BRILLIANCE: 128, BALANCE: 256, EARLY_SUPPORTER: 512,
    BUG_HUNTER_2: 16384, DEV_VERIFIED: 131072, MOD_ALUMNI: 262144, ACTIVE_DEVELOPER: 4194304
};
const BADGE_BITS = Object.values(FLAG).reduce((bits, flag) => bits | flag, 0);
const badgeIcon = hash => `https://cdn.discordapp.com/badge-icons/${hash}.png`;
// key: the setting; id: Discord's badge id; icon: Discord's badge picture; symbol: the icon by the switch
const BADGES = [
    { key: "staff", flag: FLAG.STAFF, id: "staff", label: "Discord Staff", icon: "5e74e9b61934fc1f67c65515d1f7e60d", symbol: "StaffBadge" },
    { key: "partner", flag: FLAG.PARTNER, id: "partner", label: "Partnered Server Owner", icon: "3f9748e53446a137a052f3454e2de41e", symbol: "Server" },
    { key: "modAlumni", flag: FLAG.MOD_ALUMNI, id: "certified_moderator", label: "Moderator Programs Alumni", icon: "fee1624003e2fee35cb398e125dc479b", symbol: "ShieldUser" },
    { key: "hypesquad", flag: FLAG.HYPESQUAD, id: "hypesquad", label: "HypeSquad Events", icon: "bf01d1073931f921909045f3a39fd264", symbol: "Badge" },
    { key: "bravery", flag: FLAG.BRAVERY, id: "hypesquad_house_1", label: "HypeSquad Bravery", icon: "8a88d63823d8a71cd5e390baa45efa02", symbol: "Shield" },
    { key: "brilliance", flag: FLAG.BRILLIANCE, id: "hypesquad_house_2", label: "HypeSquad Brilliance", icon: "011940fd013da3f7fb926e4a1cd2e618", symbol: "Shield" },
    { key: "balance", flag: FLAG.BALANCE, id: "hypesquad_house_3", label: "HypeSquad Balance", icon: "3aa41de486fa12454c3761e8e223442e", symbol: "Shield" },
    { key: "earlySupporter", flag: FLAG.EARLY_SUPPORTER, id: "early_supporter", label: "Early Supporter", icon: "7060786766c9c840eb3019e725d2b358", symbol: "Heart" },
    { key: "bugHunter2", flag: FLAG.BUG_HUNTER_2, id: "bug_hunter_level_2", label: "Bug Hunter Level 2", icon: "848f79194d4be5ff5f81505cbd0ce1e6", symbol: "Bug" },
    { key: "bugHunter1", flag: FLAG.BUG_HUNTER_1, id: "bug_hunter_level_1", label: "Bug Hunter Level 1", icon: "2717692c7dca7289b35297368a940dd0", symbol: "Bug" },
    { key: "devVerified", flag: FLAG.DEV_VERIFIED, id: "verified_developer", label: "Early Verified Bot Developer", icon: "6df5892e0f35b051f8b61eace34f4967", symbol: "Star" },
    { key: "activeDeveloper", flag: FLAG.ACTIVE_DEVELOPER, id: "active_developer", label: "Active Developer", icon: "6bdc42827a38498929a4920da12695d9", symbol: "Star" }
];
const flagBadge = flag => BADGES.find(badge => badge.flag === flag);
const SPECIAL_BADGES = {
    oldname: { id: "legacy_username", label: "Old username", icon: badgeIcon("6de6d34650760ba5551a79732e98ed60") },
    quest: { id: "quest_completed", label: "Completed a quest", icon: badgeIcon("7d9ae358c8c5e118768335dbe68b4fb8") },
    meadow: { id: "april_fools_2026", label: "Last Meadow Online", icon: badgeIcon("ca105ad9cfc8580c765101d17bbb2323") },
    orbs: { id: "orb_profile_badge", label: "Orbs — Apprentice", icon: badgeIcon("83d8a1eb09a8d64e59233eec5d4d5c2d") },
    gift_patron: { id: "gift_patron", label: "Gifting — Patron", icon: "https://cdn.discordapp.com/assets/content/5a2c578f82445956549c6454a2d65f8ba35b53f59120a4aa55855098ce5a653d.png" },
    gift_champion: { id: "gift_champion", label: "Gifting — Champion", icon: "https://cdn.discordapp.com/assets/content/ac865fd339fbaa75d77278cd695936f168cd9b88dbbd72fdaeb76174bc0039d3.png" },
    gift_luminary: { id: "gift_luminary", label: "Gifting — Luminary", icon: "https://cdn.discordapp.com/assets/content/35885be90179a2b4cc4e29aaf1285fe561c837f037aa805df40e921fd8db4867.png" },
    gift_icon: { id: "gift_icon", label: "Gifting — Icon", icon: "https://cdn.discordapp.com/assets/content/70b46c1ea400bc57e2d5ac937c70b7ef25599feb1c62d7817c257f19051f1460.png" },
    gift_hero: { id: "gift_hero", label: "Gifting — Hero", icon: "https://cdn.discordapp.com/assets/content/779d517e251fd2f6c4d64b4bf5839ea20cc5e061a2f971c7811ab2486ccf4553.png" },
    gift_legendary: { id: "gift_legendary", label: "Gifting — Legendary", icon: "https://cdn.discordapp.com/assets/content/eb5ce89c01c7884a614b5be0ebadb0d86215b61b55c04a01d27cffb131b4a070.png" }
};
const GIFT_IDS = ["gift_patron", "gift_champion", "gift_luminary", "gift_icon", "gift_hero", "gift_legendary"];
const SPECIAL_ORDER = ["oldname", "quest", "meadow", "orbs", ...GIFT_IDS];
const NITRO_LEVELS = [
    ["Nitro (0 months)", "2ba85e8026a8614b640c2837bcdfe21b"], ["Bronze (1 month)", "4f33c4a9c64ce221936bd256c356f91f"],
    ["Silver (3 months)", "4514fab914bdbfb4ad2fa23df76121a6"], ["Gold (6 months)", "2895086c18d5531d499862e41d1155a6"],
    ["Platinum (12 months)", "0334688279c8359120922938dcb1d6f8"], ["Diamond (24 months)", "0d61871f72bb9a33a7ae568c1fb4f20a"],
    ["Emerald (36 months)", "11e2d339068b55d3a506cff34d3780f3"], ["Ruby (60 months)", "cd5e2cfd9d7f27a8cdcd3e8a8d5dc9f4"],
    ["Opal (72 months)", "5b154df19c53dce2af92c9b61e6be5e2"]
];
const NITRO_LEVEL_MONTHS = [0, 1, 3, 6, 12, 24, 36, 60, 72];
const BOOST_LEVELS = [
    ["1 Month", "51040c70d4f20a921ad6674ff86fc95c"], ["2 Months", "0e4080d1d333bc7ad29ef6528b6f2fb7"], ["3 Months", "72bed924410c304dbe3d00a6e593ff59"],
    ["6 Months", "df199d2050d3ed4ebf84d64ae83989f8"], ["9 Months", "996b3e870e8a22ce519b3a50e6bdd52f"], ["12 Months", "991c9f39ee33d7537d9f408c3e53141e"],
    ["15 Months", "cb3ae83c15e970e8f3d410bc62cb8b99"], ["18 Months", "7142225d31238f6387d9f09efaa02759"], ["24 Months", "ec92202290b48d0879b7413d2dde3bab"]
];
const BOOST_MONTHS = [1, 2, 3, 6, 9, 12, 15, 18, 24];
const asset = hash => `https://cdn.discordapp.com/assets/content/${hash}.png`;
const TIERED_BADGES = [
    {
        key: "account_age", label: "Account Age", tiers: [
            ["Seed", "8da9339b9d405f0194947e607c839b1bd43436211e5bf07fe7f4ce005578e9e4"], ["Sprout", "f12847ebadd9022c3d67e5b31b5f3608e1ff48a222528fb6059e0fd310fc71b7"],
            ["Sapling", "dccc28b53d39406e65e76541d6b940b23a9d31ef418100d77d6eb30c4adb9098"], ["Bud", "7c0a10981060861722c0216fd6c01a9fd8b10accbd3d6a04dcde275896e82e8b"],
            ["Blossom", "52c374af536a4621a65503b4350f7459e3d00f3ed4e3b941c3902c0d9af45f4a"], ["Redwood", "8041acaf604df1ace1ad2a12fd020513e50dfdd09899dc2e455e622d41c91000"],
            ["Sequoia", "7c5a1b1ce27181145c7e37bf6ad323353c14e8db201cfa3cb336292ad9a5d03d"], ["Bristlecone", "53b3a2b4307df9dfc05a4c9da977baa4a6fd822f5a3d24843f949d1c93398322"],
            ["Stromatolite", "d30993594816cc6035041941291dc7a5862e55676ce85eef91f89fd0c59f2931"], ["Primordial", "1930d04a8a1d0aba6f97b19b7e7b87158ab154ebffd5468d6ada66671285968b"]
        ]
    },
    {
        key: "streaming", label: "Streaming", tiers: [
            ["Newcomer", "571a6f607289dfc034d5735ea020bb53f29e9d53dcc54ee852f9f070538ff73a"], ["Fledgling", "3e1ec0a72ca812e53ecd53d55c18c2d9765cc89eee08b1e74f7e0bdbfe2e96a2"],
            ["Breakout", "443707ffced738635bb0ee5c054544c67ec9dfab63b03e661bc1295d5399cac7"], ["Standout", "522de4edcb75e0544633b9ccb55c58d672c4a2fa70a81231bd42bb56cd6555bd"],
            ["Trendsetter", "9482ad3a1104986a4cce2979291c733eca0707f6218ddfb6ff36e32e3fd709e9"], ["Headliner", "2cf2a4ab39800a963efdb900b823dc8ccb23464434f3e11d329851ae566cac22"],
            ["Star", "20e0b4ff7fc63681efe95082a69f9bfe7259f1485fa6fa6cebaf709336f42b90"], ["Sensation", "7ceb7fc55dba1fd4c4c5a9acd8345e3b74bca789bf8503445f3bf89109ae47a4"],
            ["Visionary", "5fbabf24366e08c5f7a56219d7d39f29c41034b5bd091573600f07a904af0035"], ["Phenomenon", "dd20ac476f0bb7ea9a553abc699c0d6b9854a3f802187e3bf9bf2e45c37a766a"]
        ]
    },
    {
        key: "game_time", label: "Game Time", tiers: [
            ["Casual", "c2844b37da74241525c1001c2ae5dd2719beb0095af8f88dcb35a37ceb0e1892"], ["Recreational", "157b789531c602542070e680c410d74275e796b6c45cd717292f6d2a59593972"],
            ["Dedicated", "d6ab0696aae97fca8e6b2b88d4117f09f9ea895d4f0cebee770564369ff06873"], ["Committed", "cc1edd8d955872cd9fbd9bafec80c973287817560d0895587686e3e1671a698e"],
            ["Serious", "4039caeef586467d50939f3154f87828645d6f1bd699b8f0c1da686b02cefe68"], ["Devoted", "3d39b6cef7f00fe9e2d51f229034650b900481823af05d09e6537e912de30301"],
            ["Seasoned", "46512ce94203c84d7919904acfbd07fc5a8316010a610b8fd6a1cc937e5ac75e"], ["Ironclad", "9bff716e6bae2ef42dc959bac05a0dfc480bf89484c111ed7fb4aa0332cb22d8"],
            ["Unshakeable", "1f51d59934543176d8b585c4e5a62d77ca3677c6e26ae4da74b1b639f9091b5e"], ["Eternal", "8a62ba720addf7584d3e7f82170104e6a2b35aea4aba5ffc7260cfd706f40c37"]
        ]
    },
    {
        key: "game_variety", label: "Game Variety", tiers: [
            ["Sampler", "cbd75cae9bca1c49b35eb0d9c189af4c8604b4f69a1de17ae550db9f03cbd371"], ["Dabbler", "c9fe2cefaf224c0fb73a5fe11476987930809fa307069deb8bbb2f0b99bac545"],
            ["Enthusiast", "e016406cec55df228f6e4e7ee9ec5ac10cf0ccd5037c5926da5c26c44e32d374"], ["Ranger", "7265bc6f9ff0a47962dafe01b6f9c8f75927392aaf48d48c3619d123d2b584f5"],
            ["Explorer", "ffd4938d41c57d27fec0f253a54756c40add56f761c5b1471b531d838e8669db"], ["Adventurer", "dcfdce8dfc254b6e8fa9cfba5dcd918f027e27554c3aa2403fe01eb319cf2194"],
            ["Voyager", "183d6521c3696b0b42f73dd9c319307490982a5dffdc34a923b760d82b20916a"], ["Maverick", "84d4695cdcbb350ad5385c06e87caf06835872135625a8bff6bac300af858412"],
            ["Polymath", "1d8d9e3254727d1a1c01b194f2d01ade4525dc8b85c39b877af09768eaf031be"], ["Universalist", "4731855cd51c1d45fd14dc088b80815ea0562a353b48db369092019fbcb44ec7"]
        ]
    }
];

// ---- What a shared profile may hold (Endcord's sanitizeShared) -------------------------------------------------------

const DISCORD_CDN = /^https:\/\/(?:cdn\.discordapp\.com|media\.discordapp\.net)\/[\w\-./?=&%]{1,600}$/;
const ANY_HTTPS = /^https:\/\/[\w\-.]+(?::\d+)?\/[\w\-./?=&%~+:@!$,;]{0,1500}$/;
const TOKEN = /^[\w.-]{1,80}$/;
const SNOWFLAKE = /^\d{1,25}$/;
const ASSET_PATH = /^(?!.*\.\.)[\w\-./]{1,160}$/;
const PALETTE = /^[a-z_]{1,40}$/;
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
const own = (object, key) => Object.prototype.hasOwnProperty.call(object, key);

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
        const known = id => typeof id === "string" && (own(SPECIAL_BADGES, id) || BADGES.some(badge => String(badge.flag) === id));
        const ids = [...new Set(raw.customBadgeIds.filter(known))];
        if (ids.length) out.customBadgeIds = ids;
    }
    if (raw.tieredBadges && typeof raw.tieredBadges === "object" && !Array.isArray(raw.tieredBadges)) {
        const tiers = {};
        for (const [key, tier] of Object.entries(raw.tieredBadges).slice(0, 20)) {
            const type = TIERED_BADGES.find(entry => entry.key === key);
            if (type && int(tier, 0, type.tiers.length - 1) !== undefined) tiers[key] = tier;
        }
        if (Object.keys(tiers).length) out.tieredBadges = tiers;
    }
    const plate = raw.nameplate;
    if (plate && typeof plate === "object") {
        const skuId = matching(plate.skuId, SNOWFLAKE);
        const path = matching(plate.asset, ASSET_PATH);
        if (skuId && path) {
            const nameplate = { skuId, asset: path };
            const label = text(plate.label, 80);
            const palette = matching(plate.palette, PALETTE);
            if (label) nameplate.label = label;
            if (palette) nameplate.palette = palette;
            out.nameplate = nameplate;
        }
    }
    const styles = raw.displayNameStyles;
    if (styles && typeof styles === "object" && Array.isArray(styles.colors) && styles.colors.length <= 4) {
        const fontId = int(styles.fontId, 0, 1_000_000);
        const effectId = int(styles.effectId, 0, 1_000_000);
        const colors = styles.colors.filter(color => int(color, 0, 0xffffff) !== undefined);
        if (fontId !== undefined && effectId !== undefined) out.displayNameStyles = { fontId, effectId, colors };
    }
    return Object.keys(out).length ? out : null;
}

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
        if (typeof ref === "string" && ref.startsWith("att:")) raw[key] = (attachments ?? []).find(file => file.filename === ref.slice(4))?.url;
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
    let badges = (shared.customBadgeIds?.length ?? 0) + Object.keys(shared.tieredBadges ?? {}).length;
    for (let flags = (shared.badgeFlags ?? 0) & BADGE_BITS; flags; flags &= flags - 1) badges++;
    if (badges) parts.push(`${badges} badge${badges === 1 ? "" : "s"}`);
    const features = [
        ["avatar", "Avatar"], ["banner", "Banner"], ["decorationAsset", "Decoration"], ["profileEffectId", "Effect"],
        ["profileFrameId", "Frame"], ["nameplate", "Nameplate"], ["displayNameStyles", "Name style"], ["bio", "Bio"]
    ];
    for (const [key, label] of features) if (shared[key]) parts.push(label);
    return parts.join(" · ") || "Endcord profile";
}
const hidden = shared => JSON.stringify(shared).replace(/[|`<]/g, char => `\\u${char.charCodeAt(0).toString(16).padStart(4, "0")}`);

/** Endcord's share message; local-only fields and pictures off Discord's servers stay out. Too long, the bio is cut, then dropped */
function writeProfileMessage(data) {
    const shared = { ...data };
    for (const key of ["email", "phone", "copiedUserId"]) delete shared[key];
    for (const key of ["avatar", "banner"]) if (shared[key] && !DISCORD_CDN.test(shared[key])) delete shared[key];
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

function fingerprint(data) {
    const source = data ? writeProfileMessage(data).content : "";
    let hash = 2166136261;
    for (let i = 0; i < source.length; i++) hash = Math.imul(hash ^ source.charCodeAt(i), 16777619);
    return `${(hash >>> 0).toString(36)}.${source.length}`;
}

// ---- Endcord's data rules --------------------------------------------------------------------------------------------

function hasAnyCustomData(pd) {
    if (!pd) return false;
    return Boolean(pd.username || pd.globalName || pd.avatar || pd.banner || pd.bio || pd.pronouns || pd.accentColor != null
        || pd.accentColor2 != null || pd.profileEffectId || pd.profileFrameId || pd.decorationAsset || pd.nameplate || pd.displayNameStyles
        || (pd.badgeFlags ?? 0) > 0 || pd.customBadgeIds?.length || Object.keys(pd.tieredBadges ?? {}).length
        || (pd.nitroLevel ?? -1) >= 0 || (pd.boostMonths ?? -1) >= 0 || pd.nitro || pd.oldName || pd.createdAt);
}

function hasCustomBadgesConfigured(pd) {
    if (!pd) return false;
    return (pd.badgeFlags ?? 0) > 0 || Boolean(pd.customBadgeIds?.length) || Object.keys(pd.tieredBadges ?? {}).length > 0
        || (pd.nitroLevel ?? -1) >= 0 || (pd.boostMonths ?? -1) >= 0;
}

function wantsNitroLook(pd) {
    if (!pd || pd.nitro === false) return false;
    return Boolean(pd.nitro || pd.banner || pd.profileEffectId || pd.profileFrameId || pd.accentColor != null
        || (pd.nitroLevel ?? -1) >= 0 || (pd.boostMonths ?? -1) >= 0);
}

const monthsAgo = months => {
    const since = new Date();
    since.setMonth(since.getMonth() - months);
    return since.toISOString();
};
function nitroSince(pd) {
    if (pd?.nitroSince && /^\d{4}-\d{2}-\d{2}$/.test(pd.nitroSince)) return `${pd.nitroSince}T12:00:00+00:00`;
    return monthsAgo(NITRO_LEVEL_MONTHS[pd?.nitroLevel ?? 0] ?? 0);
}

// ---- The settings (the Custom Profile page) ------------------------------------------------------------------------

// Settings come back to the page sorted by key, so each carries its place
let place = 0;
const onPage = (section, setting) => ({ page: "profile", section, restartNeeded: true, order: place++, ...setting });
const choiceList = (labels, none = "None") => [{ label: none, value: -1 }, ...labels.map((label, index) => ({ label, value: index }))];
const PROFILE_SETTINGS = {
    username: onPage("Profile", { type: "string", default: "", description: "Username", placeholder: "my_username_00", icon: "Pencil" }),
    globalName: onPage("Profile", { type: "string", default: "", description: "Display name", placeholder: "My Name", icon: "PencilSparkle" }),
    avatar: onPage("Profile", { type: "string", default: "", description: "Profile picture", placeholder: "https://cdn.discordapp.com/…", note: "A link to a picture. Others see it when it's on cdn.discordapp.com.", icon: "Image" }),
    banner: onPage("Profile", { type: "string", default: "", description: "Banner", placeholder: "https://cdn.discordapp.com/…", note: "A link to a picture. Others see it when it's on cdn.discordapp.com.", icon: "ImageSparkle" }),
    nitro: onPage("Profile", { type: "boolean", default: false, description: "Simulate Nitro", note: "Enables gradient profile color", icon: "NitroWheel" }),
    bio: onPage("About", { type: "string", default: "", description: "Bio", placeholder: "My description..." }),
    pronouns: onPage("About", { type: "string", default: "", description: "Pronouns", placeholder: "he/him" }),
    accentColor: onPage("Profile color (Nitro — gradient possible)", { type: "color", default: "", description: "Color 1", placeholder: "#5865f2" }),
    accentColor2: onPage("Profile color (Nitro — gradient possible)", { type: "color", default: "", description: "Color 2", placeholder: "#eb459e (optional)" }),
    createdAt: onPage("Account", { type: "string", default: "", description: "Account creation date", placeholder: "2010-06-29", note: "Shared with other Endcord users; Phoenix itself shows the real date.", icon: "Calendar" }),
    email: onPage("Account", { type: "string", default: "", description: "Email address (local display)", placeholder: "name@example.com" }),
    phone: onPage("Account", { type: "string", default: "", description: "Phone (local display)", placeholder: "+1 555 010 0199" }),
    ...Object.fromEntries(BADGES.map(badge => [badge.key, onPage("Badges", { type: "boolean", default: false, description: badge.label, icon: badge.symbol })])),
    nitroLevel: onPage("Badges", { type: "select", default: -1, description: "Nitro", options: choiceList(NITRO_LEVELS.map(([label]) => label)), icon: "NitroWheel" }),
    nitroSince: onPage("Badges", { type: "string", default: "", description: "Nitro date", placeholder: "2020-01-31", note: "When the Nitro badge says you subscribed; empty is as long ago as the level takes.", icon: "Calendar" }),
    boostLevel: onPage("Badges", { type: "select", default: -1, description: "Server Booster", options: choiceList(BOOST_LEVELS.map(([label]) => label)), icon: "BoostGem" }),
    oldName: onPage("Badges", { type: "string", default: "", description: "Old username", placeholder: "name#1234", note: "Shows the old-name badge: Originally known as …", icon: "Clock" }),
    quest: onPage("Badges", { type: "boolean", default: false, description: "Completed a quest", icon: "Quests" }),
    meadow: onPage("Badges", { type: "boolean", default: false, description: "Last Meadow Online", icon: "Star" }),
    orbs: onPage("Badges", { type: "boolean", default: false, description: "Orbs — Apprentice", icon: "Orbs" }),
    gift: onPage("Badges", { type: "select", default: "", description: "Gifting", icon: "Gift",
        options: [{ label: "None", value: "" }, ...GIFT_IDS.map(id => ({ label: SPECIAL_BADGES[id].label.replace("Gifting — ", ""), value: id }))] }),
    ...Object.fromEntries(TIERED_BADGES.map(type => [`tier_${type.key}`,
        onPage("Badges", { type: "select", default: -1, description: type.label, options: choiceList(type.tiers.map(([label]) => label)), icon: "Badge" })])),
    decorationAsset: onPage("Collectibles", { type: "string", default: "", description: "Avatar decoration", placeholder: "a_… or the decoration's asset id", icon: "Sparkles" }),
    profileEffectId: onPage("Collectibles", { type: "string", default: "", description: "Profile Effect", placeholder: "The effect's id", icon: "StarShooting" }),
    profileFrameId: onPage("Collectibles", { type: "string", default: "", description: "Profile frame", placeholder: "The frame's id", icon: "ImageSparkle" }),
    nameplateSku: onPage("Collectibles", { type: "string", default: "", description: "Nameplate", placeholder: "The nameplate's id", icon: "Badge" }),
    nameplateAsset: onPage("Collectibles", { type: "string", default: "", description: "Nameplate asset", placeholder: "nameplates/…/" }),
    nameplatePalette: onPage("Collectibles", { type: "string", default: "", description: "Nameplate palette", placeholder: "crimson" }),
    nameFont: onPage("Display name style", { type: "string", default: "", description: "Font", placeholder: "A number, as Discord numbers its fonts", icon: "PaintbrushThin" }),
    nameEffect: onPage("Display name style", { type: "string", default: "", description: "Effect", placeholder: "A number, as Discord numbers its effects" }),
    nameColor1: onPage("Display name style", { type: "color", default: "", description: "Color 1" }),
    nameColor2: onPage("Display name style", { type: "color", default: "", description: "Color 2" })
};

const color = value => {
    const match = /^#?([0-9a-f]{6})$/i.exec(String(value ?? "").trim());
    return match ? parseInt(match[1], 16) : undefined;
};
const trimmed = value => String(value ?? "").trim();

/** The profile Endcord's data model holds, from the settings: the same fields, the same rules */
function profileFromSettings(s) {
    const data = {};
    for (const key of ["username", "globalName", "bio", "pronouns", "oldName", "decorationAsset", "profileEffectId", "profileFrameId", "email", "phone"]) {
        const value = key === "bio" ? String(s[key] ?? "") : trimmed(s[key]);
        if (value.trim()) data[key] = value;
    }
    for (const key of ["avatar", "banner"]) {
        const link = matching(trimmed(s[key]), ANY_HTTPS);
        if (link) data[key] = link;
    }
    const created = day(trimmed(s.createdAt));
    if (created) data.createdAt = created;
    const accent = color(s.accentColor);
    if (accent !== undefined) data.accentColor = accent;
    const accent2 = color(s.accentColor2);
    if (accent2 !== undefined) data.accentColor2 = accent2;
    if (s.nitro) data.nitro = true;
    const flags = BADGES.reduce((bits, badge) => (s[badge.key] ? bits | badge.flag : bits), 0);
    if (flags) data.badgeFlags = flags;
    if (s.nitroLevel >= 0) data.nitroLevel = s.nitroLevel;
    const since = day(trimmed(s.nitroSince));
    if (since && s.nitroLevel >= 0) data.nitroSince = since;
    if (s.boostLevel >= 0) data.boostMonths = s.boostLevel;
    const special = [];
    if (data.oldName) special.push("oldname");
    for (const key of ["quest", "meadow", "orbs"]) if (s[key]) special.push(key);
    if (GIFT_IDS.includes(s.gift)) special.push(s.gift);
    if (special.length) data.customBadgeIds = special;
    const tiers = {};
    for (const type of TIERED_BADGES) {
        const tier = s[`tier_${type.key}`];
        if (Number.isInteger(tier) && tier >= 0 && tier < type.tiers.length) tiers[type.key] = tier;
    }
    if (Object.keys(tiers).length) data.tieredBadges = tiers;
    const skuId = matching(trimmed(s.nameplateSku), SNOWFLAKE);
    const plateAsset = matching(trimmed(s.nameplateAsset), ASSET_PATH);
    if (skuId && plateAsset) {
        data.nameplate = { skuId, asset: plateAsset };
        const palette = matching(trimmed(s.nameplatePalette), PALETTE);
        if (palette) data.nameplate.palette = palette;
    }
    const fontId = /^\d{1,7}$/.test(trimmed(s.nameFont)) ? Number(trimmed(s.nameFont)) : undefined;
    const effectId = /^\d{1,7}$/.test(trimmed(s.nameEffect)) ? Number(trimmed(s.nameEffect)) : undefined;
    if (fontId !== undefined && effectId !== undefined) {
        data.displayNameStyles = { fontId, effectId, colors: [color(s.nameColor1), color(s.nameColor2)].filter(value => value !== undefined) };
    }
    return data;
}

/** The badges a profile shows, in Discord's order (Endcord's buildUserBadgesArray) */
function badgesOf(data, image) {
    const out = [];
    const flags = data.badgeFlags ?? 0;
    const badge = (id, description, icon) => (icon ? { id, description, icon, link: "https://discord.com" } : null);
    const push = entry => entry && out.push(entry);
    const flagged = flag => {
        const found = flagBadge(flag);
        if (found && flags & flag) push(badge(found.id, found.label, found.icon));
    };
    flagged(FLAG.STAFF);
    if (data.nitroLevel !== undefined && data.nitroLevel >= 0 && NITRO_LEVELS[data.nitroLevel]) {
        const [label, icon] = NITRO_LEVELS[data.nitroLevel];
        push(badge("premium", label, icon));
    }
    [FLAG.PARTNER, FLAG.MOD_ALUMNI, FLAG.HYPESQUAD, FLAG.BRAVERY, FLAG.BRILLIANCE, FLAG.BALANCE, FLAG.EARLY_SUPPORTER].forEach(flagged);
    if (data.boostMonths !== undefined && data.boostMonths >= 0 && BOOST_LEVELS[data.boostMonths]) {
        const [label, icon] = BOOST_LEVELS[data.boostMonths];
        push(badge(`guild_booster_lvl${data.boostMonths + 1}`, `Server Boost - ${label}`, icon));
    }
    [FLAG.BUG_HUNTER_2, FLAG.BUG_HUNTER_1, FLAG.DEV_VERIFIED, FLAG.ACTIVE_DEVELOPER].forEach(flagged);
    const ids = [...(data.customBadgeIds ?? [])].sort((a, b) => {
        const rank = id => (SPECIAL_ORDER.includes(id) ? SPECIAL_ORDER.indexOf(id) : 999);
        return rank(a) - rank(b);
    });
    let giftShown = false;
    for (const id of ids) {
        if (GIFT_IDS.includes(id)) {
            if (giftShown) continue;
            giftShown = true;
        }
        if (own(SPECIAL_BADGES, id)) {
            const special = SPECIAL_BADGES[id];
            const description = id === "oldname" && data.oldName ? `Originally known as ${data.oldName}` : special.label;
            const hash = /badge-icons\/([0-9a-f]{32})\.png$/.exec(special.icon)?.[1];
            push(badge(special.id, description, hash ?? image(special.icon)));
        } else {
            const found = BADGES.find(entry => String(entry.flag) === id);
            if (found) push(badge(found.id, found.label, found.icon));
        }
    }
    for (const type of TIERED_BADGES) {
        const tier = data.tieredBadges?.[type.key];
        if (tier != null && type.tiers[tier]) {
            const [label, hash] = type.tiers[tier];
            push(badge(`tier_${type.key}`, `${type.label} - ${label}`, image(asset(hash))));
        }
    }
    return out;
}

/** Badges other plugins put on a profile before this one ran: their pictures are stand-ins, never Discord's hashes */
const fromPlugins = badges => (Array.isArray(badges) ? badges : []).filter(entry => typeof entry?.icon === "string" && entry.icon.startsWith("ecec"));

export default definePlugin({
    name: "CustomProfile",
    description: "Visually customize your Discord profile (username, PFP, banner, badges, bio...). Other Endcord users see it too.",
    authors: [{ name: "rootpoi" }],
    version: "2.0.0",
    category: "social",
    tags: ["popular", "Customisation", "Appearance"],
    restartNeeded: true,
    settings: {
        showOthers: { type: "boolean", default: true, description: "Show the profiles other Endcord users made with CustomProfile" },
        ...PROFILE_SETTINGS
    },
    actions: {
        open: { label: "Open Custom Profile", description: "Edit your profile: names, pictures, colours, badges and decorations", opens: "profile", page: "profile", alsoInSettings: true, order: 0 },
        share: { label: "Share", description: "Copies your profile in Endcord's format, to send in the profiles channel", page: "profile", primary: true, alsoInSettings: true, order: 1 },
        join: { label: "Join the Endcord server", description: "The profiles channel is on the Endcord server: join it to share and see profiles", page: "profile", order: 2 }
    },
    start(ctx) {
        // Other Endcord users' profiles: user id -> { m: message id, d: data }, checked again as Endcord does: the file can be edited
        const saved = ctx.storage.get("shared");
        const cache = { channel: PROFILES_CHANNEL_ID, newest: null, profiles: {} };
        if (saved?.profiles && saved.channel === PROFILES_CHANNEL_ID) {
            cache.newest = typeof saved.newest === "string" && SNOWFLAKE.test(saved.newest) ? saved.newest : null;
            for (const [id, entry] of Object.entries(saved.profiles)) {
                const data = sanitizeShared(entry?.d);
                if (data && SNOWFLAKE.test(id) && typeof entry.m === "string" && SNOWFLAKE.test(entry.m)) cache.profiles[id] = { m: entry.m, d: data };
            }
        }
        const save = () => ctx.storage.set("shared", cache);
        const applied = [];
        const guilds = new Set();
        let me = ctx.discord.me()?.id ?? null;

        const mine = () => {
            const data = profileFromSettings(ctx.settings);
            return hasAnyCustomData(data) ? data : null;
        };
        const image = url => ctx.ui.image(url);
        const isMe = userId => Boolean(userId && (userId === me || userId === "@me"));
        const profileFor = userId => {
            if (!userId) return null;
            if (isMe(userId)) return mine();
            return ctx.settings.showOthers ? (cache.profiles[userId]?.d ?? null) : null;
        };

        // What a user object carries (Endcord's fakeCurrentUser): the display name only for this account, as Endcord
        const userFields = (data, self) => {
            const fields = {};
            if (data.username) fields.username = data.username;
            if (self && data.globalName) fields.global_name = data.globalName;
            const avatar = data.avatar && image(data.avatar);
            if (avatar) fields.avatar = avatar;
            const banner = data.banner && image(data.banner);
            if (banner) fields.banner = banner;
            if (data.accentColor !== undefined) fields.accent_color = data.accentColor;
            if ((data.badgeFlags ?? 0) > 0) fields.public_flags = data.badgeFlags;
            if (data.decorationAsset) fields.avatar_decoration_data = { asset: data.decorationAsset, sku_id: data.decorationAsset, expires_at: null };
            if (data.nameplate) {
                const { skuId, asset: path, label, palette } = data.nameplate;
                fields.collectibles = { nameplate: { sku_id: skuId, asset: path, label: label ?? "", palette: palette ?? "", expires_at: null } };
            }
            if (data.displayNameStyles) {
                const { fontId, effectId, colors } = data.displayNameStyles;
                fields.display_name_styles = { font_id: fontId, effect_id: effectId, colors };
            }
            if (self && data.email) fields.email = data.email;
            if (self && data.phone) fields.phone = data.phone;
            return fields;
        };

        // Lays every known profile over its user; again whenever one changes
        const sync = () => {
            for (const dispose of applied.splice(0)) dispose();
            const wanted = [];
            const own = mine();
            if (own) wanted.push(["@me", own, true]);
            if (ctx.settings.showOthers) {
                for (const [userId, entry] of Object.entries(cache.profiles)) if (!isMe(userId)) wanted.push([userId, entry.d, false]);
            }
            for (const [userId, data, self] of wanted) {
                const fields = userFields(data, self);
                if (Object.keys(fields).length) applied.push(ctx.ui.overrideUser(userId, fields));
            }
        };
        sync();

        // The profile Discord opens (Endcord's hookUserProfile)
        ctx.http.onResponse({ method: "GET", path: "/users/:id/profile" }, response => {
            const body = response.body;
            const userId = body?.user?.id;
            const data = profileFor(userId);
            if (!data) return;
            const profile = { ...(body.user_profile ?? {}) };
            const changed = { ...body };
            if (data.bio) profile.bio = data.bio;
            if (data.pronouns) profile.pronouns = data.pronouns;
            if (data.accentColor != null) profile.accent_color = data.accentColor;
            const banner = data.banner && image(data.banner);
            if (banner) {
                profile.banner = banner;
                changed.premium_type = 2;
            }
            if (data.profileEffectId) {
                profile.profile_effect = { id: data.profileEffectId, sku_id: data.profileEffectId, expires_at: null };
                changed.premium_type ??= 2;
            }
            if (wantsNitroLook(data)) {
                changed.premium_type = 2;
                if (data.accentColor != null) profile.theme_colors = [data.accentColor, data.accentColor2 ?? data.accentColor];
                changed.premium_since = nitroSince(data);
                const boost = data.boostMonths ?? -1;
                changed.premium_guild_since = boost >= 0 ? monthsAgo(BOOST_MONTHS[boost] ?? 1) : null;
            }
            // Custom badges replace the account's own Discord badges; the ones other plugins added stay after them
            if (hasCustomBadgesConfigured(data)) changed.badges = [...badgesOf(data, image), ...fromPlugins(body.badges)];
            if (data.oldName) changed.legacy_username = data.oldName;
            changed.user_profile = profile;
            return { body: changed };
        });

        // ---- The profiles channel ----
        const newer = (a, b) => (a.length !== b.length ? a.length > b.length : a > b);
        const take = message => {
            if (message?.channel_id !== PROFILES_CHANNEL_ID || !message.author?.id || typeof message.content !== "string") return false;
            if (cache.newest == null || newer(message.id, cache.newest)) cache.newest = message.id;
            const author = message.author.id;
            const current = cache.profiles[author];
            if (current && !newer(message.id, current.m)) return false;
            const data = readProfileMessage(message.content, message.attachments);
            if (!data) return false;
            cache.profiles[author] = { m: message.id, d: data };
            if (isMe(author)) {
                // Shared: by Share, by /shareprofile, or from another computer
                ctx.storage.set("published", { f: fingerprint(data), m: message.id });
            }
            return true;
        };
        const onMessage = message => {
            if (take(message)) {
                save();
                sync();
            }
        };
        ctx.gateway.on("MESSAGE_CREATE", onMessage);
        ctx.gateway.on("MESSAGE_UPDATE", onMessage);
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

        // ---- Whether this account is in the Endcord server ----
        const member = () => guilds.has(PROFILES_GUILD_ID);
        ctx.gateway.on("READY", ready => {
            me = ready.user?.id ?? me;
            guilds.clear();
            for (const guild of ready.guilds ?? []) if (guild?.id) guilds.add(guild.id);
            sync();
            setTimeout(remind, FIRST_CHECK);
        });
        ctx.gateway.on("GUILD_CREATE", guild => guild?.id && guilds.add(guild.id));
        ctx.gateway.on("GUILD_DELETE", guild => {
            if (guild?.id && !guild.unavailable) guilds.delete(guild.id);
        });

        // ---- Sharing ----
        const notMemberWarning = () => {
            ctx.ui.toast("Only you can see this profile for now. Endcord users see each other's profiles through the Endcord Discord server: join it (discord.gg/endcord) and share your profile again, and everyone using Endcord sees it too.");
        };
        // Once a profile changed since it was last shared: a reminder per change, or the server warning once
        function remind() {
            const data = mine();
            const published = ctx.storage.get("published");
            if (!data && !published) return;
            if (published?.f === fingerprint(data)) return;
            if (!member()) {
                if (data && !ctx.storage.get("notMemberWarned")) {
                    ctx.storage.set("notMemberWarned", true);
                    notMemberWarning();
                }
                return;
            }
            const print = fingerprint(data);
            if (ctx.storage.get("reminded") === print) return;
            ctx.storage.set("reminded", print);
            ctx.ui.toast(data
                ? "Your custom profile changed. To share it with other Endcord users, type /shareprofile in #profiles on the Endcord server, or press Share on the Custom Profile page and paste it there."
                : "You reset your custom profile. Delete your message in #profiles on the Endcord server to take it back for everyone.");
        }
        let remindTimer = null;
        ctx.onSettingsChange(() => {
            sync();
            if (remindTimer !== null) clearTimeout(remindTimer);
            remindTimer = setTimeout(() => {
                remindTimer = null;
                remind();
            }, REMIND_AFTER);
        });

        const shareMessage = () => {
            const data = mine();
            if (!data) {
                ctx.ui.toast("There's nothing to share yet: set something on the Custom Profile page first.");
                return null;
            }
            const { content, fits } = writeProfileMessage(data);
            if (!fits) {
                ctx.ui.toast("Your profile is too long to share. Shorten it a little and try again.");
                return null;
            }
            return content;
        };
        ctx.ui.onAction("share", () => {
            const content = shareMessage();
            if (content === null) return;
            ctx.ui.copy(content);
            if (!member()) {
                notMemberWarning();
                return;
            }
            ctx.ui.toast("Copied. Paste it in #profiles on the Endcord server and send it; everyone using Endcord sees your profile then.");
        });
        ctx.ui.onAction("join", () => ctx.ui.open(PROFILES_INVITE));
        ctx.ui.onAction("open", () => {});
        ctx.commands.register({
            name: "shareprofile",
            description: "Sends your custom profile in Endcord's format; send it in #profiles on the Endcord server",
            options: [],
            execute: () => {
                const content = shareMessage();
                if (content === null) return;
                if (!member()) notMemberWarning();
                return content;
            }
        });
    }
});
