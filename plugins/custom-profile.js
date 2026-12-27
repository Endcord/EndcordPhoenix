// Port of Endcord's CustomProfile. Profiles are shared as "ecp1 <json>" messages in #profiles on the Endcord
// server, the format the Electron build reads, so the two clients see each other's profiles.
//
// Live messages can carry shared profiles. Reading history and posting to #profiles through Discord API are opt-in.

const PROFILES_GUILD_ID = "1543323763695820942";
const PROFILES_CHANNEL_ID = "1575191153672986694";
const PROFILES_INVITE = "https://discord.gg/endcord";
const PREFIX = "ecp1 ";
// ecp2 (data in a spoiler line) is still read, never written
const DATA_LINE = /\n-# \|\|ecp2 (\{[^\n]*\})\|\|$/;
const MIRROR_EVERY = 10 * 60 * 1000;
const MIRROR_BATCH = 100;
// let Discord get through its own startup first
const MIRROR_FIRST = 15_000;
const FULL_SYNC_EVERY = 12 * 60 * 60 * 1000;
const PAGE_SIZE = 100;
const PAGE_DELAY = 500;
const MOST_PAGES = 200;
const MAX_CONTENT = 2000;
// for changes made outside the page's Save button
const REMIND_AFTER = 10_000;
// the guild list arrives a moment after READY
const FIRST_CHECK = 20_000;

const FLAG = {
    STAFF: 1, PARTNER: 2, HYPESQUAD: 4, BUG_HUNTER_1: 8, BRAVERY: 64, BRILLIANCE: 128, BALANCE: 256, EARLY_SUPPORTER: 512,
    BUG_HUNTER_2: 16384, DEV_VERIFIED: 131072, MOD_ALUMNI: 262144, ACTIVE_DEVELOPER: 4194304
};
const BADGE_BITS = Object.values(FLAG).reduce((bits, flag) => bits | flag, 0);
const badgeIcon = hash => `https://cdn.discordapp.com/badge-icons/${hash}.png`;
// symbol is the icon next to the switch on the page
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

// Same rules as Endcord's sanitizeShared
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
    const json = content.startsWith(PREFIX) ? content.slice(PREFIX.length) : DATA_LINE.exec(content)?.[1];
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

// If the message is too long the bio gets cut, then dropped.
function writeProfileMessage(data) {
    const shared = sanitizeShared(data) ?? {};
    const compose = () => PREFIX + JSON.stringify(shared);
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

// Hash of the shared form, so the local profile and its posted copy compare equal
function fingerprint(data) {
    const shared = data ? sanitizeShared(data) : null;
    const source = shared ? JSON.stringify(shared) : "";
    let hash = 2166136261;
    for (let i = 0; i < source.length; i++) hash = Math.imul(hash ^ source.charCodeAt(i), 16777619);
    return `${(hash >>> 0).toString(36)}.${source.length}`;
}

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

// Snapshot of Discord's collectibles shop from 2026-12-09, newest first
// Avatar decorations: [shop id, name, picture]
const DECORATIONS = [
    ["1574550629324431561", "Snow Flurries", "a_ea9ca1dc8bb069ccea6e62cb7970ec91"],
    ["1572010333650944080", "Bunny Maid", "a_fb18f61bbccf0b818e3a4951a88239b0"],
    ["1572012360783102043", "Hold Me <3", "a_1d5cb0137e4cb142f255fa4600956d06"],
    ["1572012559715008552", "Eye See You", "a_8f70b6172e13d7934a8a02349745c4b6"],
    ["1572012891253768202", "Cat Ears Noir", "a_32e9379e4e5948e892cc29c2a87f5b90"],
    ["1572013057725436028", "Butterfly Waltz Noir", "a_d9dd0620eec037ad07b605deaa1a4c80"],
    ["1572013128617562213", "Aurora Fox Noir", "a_472135fb3346a7a149026b144b2d1c49"],
    ["1572013304388255876", "Lord of the Dead Noir", "a_de276ee9b42ceb13184943645c5f9ca9"],
    ["1572013588174999663", "Crystal Crown Noir", "a_87f9e673509915fdda4f7707037a16e5"],
    ["1572013655120281710", "Heartbloom Noir", "a_0f53d62e524a7974cdf46ae0c1e817eb"],
    ["1476286544359981149", "Hoshimi Miyabi", "a_c8092128806507a66067c174c7ec1fb7"],
    ["1476286689528774717", "Ellen Joe", "a_46317240ef6076c428700236a19aa6fd"], ["1476286348318216293", "Billy Kid", "a_f2589cca95809ff04390d2bdbf823dd8"],
    ["1476284432401825912", "Burnice White", "a_ae0a2382687f86a8a6367033c5f67bb2"], ["1476286115227893903", "Eous", "a_12f29d895aaa3c570f342d481ebc86cf"],
    ["1564412220744671322", "Deadpool", "a_902e7a3cb3bf4575007f5f2bf428ab50"], ["1564417461074272356", "Wolverine", "a_4d4cb68adc84f00a5520268fc9dc6b9c"],
    ["1556799118427553842", "The Entity", "a_2a8858b084e3ad989b46472107427d97"],
    ["1556801499403657236", "Dark Moon (Base)", "a_ad38a7dd006e5700ba9595e5e463a2a9"],
    ["1556801850206978138", "Dark Moon (Blood Moon)", "a_6cc06011b9ef1ffe3b39517ae00a0100"],
    ["1556807371660206281", "Bloodweb", "a_bb1e17c1e14d8bd73cbe06d948bbf9bd"],
    ["1556807542322106429", "Void Pumpkins", "a_8680dc0edb6204316cc50141ba60fb7b"],
    ["1561803284287717447", "Ofrenda", "a_3026bd6951300ce1a4962c18efabd967"],
    ["1559627983088783492", "Jack Skellington (Base)", "a_94ca6f57c538c0e8c76b415a69cb79f4"],
    ["1559628807718051933", "Jack Skellington (Bones)", "a_bd4f2ec24aef14f147779f1490340ffc"],
    ["1559629977685860432", "Sally's Potion", "a_7e81fa0417592ce61ca12ec98d085da4"], ["1559631197070426122", "Zero", "a_7a21b35a01e3474c922f4055d8a32727"],
    ["1559631474259398756", "Oogie Boogie (Base)", "a_f8677689e87f66cdad68b9696fbd3ece"],
    ["1559632048791097385", "Oogie Boogie (Bats)", "a_716898b73bcc334d0df92eafe1b84f40"],
    ["1545192554469920779", "Alt Raccoon", "a_628b1b338d3216a2a971083b2b2efffc"],
    ["1545192075551703201", "Snow Leopard", "a_48ea85305bdf65404273af1efa467dc3"],
    ["1545191258564075630", "Ribbon Kitten", "a_940cc58c4d1a1789c7d0ee55ce581278"],
    ["1545191973307154432", "Bunny Babe", "a_2440982ce3fe9978fcf29cdac7cb4018"],
    ["1545191881489653833", "Lunar Wolf", "a_389fc7b1f648159a29b4d3fa7cade94c"],
    ["1545564784341032960", "Fox (Ears)", "a_657d2766be35a27a8239f98c60e414c0"],
    ["1545192700209528912", "Fox (Fluffy)", "a_349e431d5f4befc7d5010364eefd8107"],
    ["1545192768341807174", "Boss Bear (Polar)", "a_456d475b768d6d3f3b1f76d2a3d9b475"],
    ["1545192974537986108", "Boss Bear (Brown)", "a_74ad27a006e3b3d3afb42fc49594c341"],
    ["1545193090808283147", "Boss Bear (Black)", "a_ea728cadf2ed3756e7917719b38b713b"],
    ["1545192163170582569", "Tiger", "a_f1c2e3a6005a8bfc3bec150569f7baca"], ["1545192421854285834", "Fox Guardian", "a_3288867bbacde931ce5f688560f9aa1c"],
    ["1545192639022768209", "Red Panda", "a_dffbc02bef8af95f3b37e72d33c49824"],
    ["1545530967433674853", "Leafy Loaf", "a_47202ff223e839a2ecf14a8b0f3ce7a1"],
    ["1545533300171346131", "Gardener's Friend", "a_e73462eef71738e4e478a55ccea7823d"],
    ["1545533418073231482", "Japanese Maple", "a_3fc0f92dd90e96adb617cd90f207f7f0"],
    ["1544102243152961646", "Rainbow Pearls", "a_98128e4c9492e5f805111b5032c3de7a"],
    ["1544102352368304179", "Rainbow Haze", "a_7f172bd579cf60092bd5912b275885a7"],
    ["1544101523082977290", "Dancing Dolphins", "a_59cc4926ae2483fa7c714bd36cc5acd9"],
    ["1541454059670605845", "Ghost Moth", "a_363732b221f45aa7e81b3be945c6e072"],
    ["1541453953760239616", "Moonflowers", "a_f6fc1d536c93a40bfdfdf3efaf5f0aca"],
    ["1541453590374256650", "Demon Horns", "a_ddcb58dc871566410f6798bf37d45ae0"],
    ["1541454236456456232", "Will-o'-the-Wisp", "a_321b7d7cde2926b0c6323933684cd091"],
    ["1538990902306152558", "Rose Filigree", "a_d943453ba3b3f0286c0a76a3b0b0f896"],
    ["1538991167511994549", "Crescent Dreams", "a_9850506c85f382f6f8af97cf6d60c000"],
    ["1538991362601656420", "Butterfly Waltz", "a_92af94f6167b9d12f8f72e6e306a5b80"],
    ["1536486483009994872", "Black Widow", "a_2646a0d9296a41380bb766c56a258b36"], ["1536486756558569482", "Motyxia", "a_387e5d2f596a3e7f47260893728dc172"],
    ["1536486899101999194", "Bug Hug", "a_b425daac2feaac4be21110dfd612ad51"], ["1536486975799038032", "Bug Reveal", "a_537eb6f8ed8d9ca4eb2fbe602aced10f"],
    ["1533913226142814238", "Lord of the Dead (Blue)", "a_68fda5e61b1957d69913b52bda6fab31"],
    ["1533913535149506670", "Lord of the Dead (Red)", "a_1970eaeb65b05a09248e69105945cb19"],
    ["1533914517329678408", "Hellflame", "a_731019cb334aa13ca110cf9e6d75b44a"],
    ["1533919242892607610", "Styx Spirits", "a_7ece3175e455ad5a40406557a8c88d6d"],
    ["1531403489727746310", "Solar Pulse", "a_e3ec2d8cccdcb68819b2910c0787d3a4"],
    ["1531405732174626986", "Crystal Crown", "a_b0b3d7cf77fd2d73145e07436acb6a40"],
    ["1531405829952245982", "Astrolabe (Gold)", "a_1a9bd997a5cfdab034f6d512ed494596"],
    ["1531406020851793950", "Astrolabe (Silver)", "a_6849a20e97b279bd835ed5526597196e"],
    ["1527811435311140984", "Dolphin Life", "a_fbef5484c1f491c3ac897e53a5478158"],
    ["1519795013586911452", "Shark Attack", "a_de336eddf0a65768f65e28285273e634"],
    ["1252404745977462836", "Chillet", "a_48b8411feb1e80a69048fc65b3275b75"], ["1252405004925669396", "Depresso", "a_b7e2813fb97fe05b0f9f29a1bb7fde41"],
    ["1252404767737778217", "Lamball", "a_949a575b693c81ced8f56a7579d0969f"], ["1252404760448077864", "Cattiva", "a_d260c70fa8f38c499fa452c3cbdc5a0c"],
    ["1252404753321689119", "Pal Sphere", "a_59ad6c57089d2291611d9f59904f38e9"], ["1252405010608951358", "Selyne", "a_0830085f29712a6f3a23a123302050b4"],
    ["1516559674776752290", "Snack Time", "a_3f5af01be989c3690d901f33dc4e508a"],
    ["1516559294819074088", "Wraithling", "a_bec26d0726a0f2eb7491a7cd40ac9c73"],
    ["1516559585601786028", "Trapped Souls", "a_9ffd1869bb54b5f4eda59512a1f4509d"],
    ["1466980253741092937", "Cycling Lights (RGB)", "a_17cf16b480d564312d0a98fd5dbb5734"],
    ["1466980253741092938", "Cycling Lights (Vaporwave)", "a_8c18ac604dd50ec43d571f18af63c79f"],
    ["1466980253741092936", "Cycling Lights (Iridescent)", "a_b1748b7c9f14bd546f35a10f8f994f8c"],
    ["1466891815113195868", "Ambient Ripples (Arctic)", "a_5b1f96fa1993f981a1ac06e2629e1eb9"],
    ["1466892956312014910", "Ambient Ripples (Lavender)", "a_1bf1a826e0705baba29afcabe366a046"],
    ["1466892957331489040", "Ambient Ripples (Bubblegum)", "a_b504c72d75cb5efd208d5ee6349e13ec"],
    ["1466892957893398777", "Ambient Ripples (Golden)", "a_74b9d1eae3f8e1dd40be25a587b3ab39"],
    ["1513657068161208404", "Woody", "a_e54f6d80d1df914c0fe3f9a51d91631e"],
    ["1513657855792906431", "Woody (Dad Bod)", "a_9897ce5d2c3ea3a556497146ddbb29de"],
    ["1513658048445550815", "Buzz Lightyear", "a_9bc062879215d7e4e152a87f93c39634"],
    ["1513660377076990114", "The Clawww", "a_77be01e933f2592c117683f32589f253"],
    ["1513660143726760126", "Andy's Room Clouds", "a_89159445e0bf6cc419df521830282e05"],
    ["1513660478654779502", "Jessie", "a_e41629f941e4934965f1182e3de80704"], ["1513660582077792449", "Bo Peep", "a_4999addbe13c79d9f8b55f0e9e7327e5"],
    ["1513660690722979860", "Rex", "a_a75fce1d7ba62f0237a1b7c72c42f341"], ["1509959424633081866", "Match Day", "a_0577e3f15bebcffbdef53cc86a234d57"],
    ["1509959759342604399", "Penalty (Red Card)", "a_1056325e3cf0530355a6a44abc968758"],
    ["1509960096577228881", "Penalty (Yellow Card)", "a_60cabc5a271010c657fc305383b01f44"],
    ["1508882842845843637", "Deepsea Dreams", "a_c07d52db7a61437a2f3d92bcdcad3242"],
    ["1508884204010737745", "Fallen Star", "a_6aa5661fb0e9943dfbb0ceb207d54954"],
    ["1508884078827540600", "Midnight Mantas", "a_d10e9efc4d97fd568e3318a3aa65e615"],
    ["1506049399703474186", "Spray Doodles", "a_68867e2b93812d18d3d58f216e99ad3c"],
    ["1503448977599627264", "Mando's Flamethrower", "a_2a3fed28dc9fad924231bb6d27834e4e"],
    ["1503449511132004553", "Sippy Soup", "a_fff53c484a7da03e67af8ea73b777654"],
    ["1500909656669687940", "Starlight Wand", "a_07a06a98a40f22c7f717fbb063eec0e3"],
    ["1500909535668473996", "Cosmic Guardian", "a_a2163cdb93b395b783a09d1458e28298"],
    ["1500908088184668302", "Enchanted Ribbon (Pink)", "a_ab3d61ff09b06bb1e762d6a577b78469"],
    ["1500908412009975970", "Enchanted Ribbon (Blue)", "a_f8593dfb05bee7e07dc87e2031f74b03"],
    ["1500908587256381571", "Enchanted Ribbon (Green)", "a_1df2f56a1f84177ecf5855e06850357f"],
    ["1500908791145955389", "Enchanted Ribbon (Purple)", "a_1110d2ad9e435ed20d27656ed4e3fe7c"],
    ["1500908955780775977", "Enchanted Ribbon (Red)", "a_48c10661910ea9ba20a8070f2cd6549f"],
    ["1500907134190354576", "Heart's Reflection", "a_0e25685f403ba17f91b70ed424ce685e"],
    ["1500909195933782167", "Fairy Wings", "a_098e92341db5d984ca066bebe558ffdf"],
    ["1500909310971220020", "Guardian Wings", "a_29b87e18aa419c48c2da8d364bbe642e"],
    ["1498445907169902712", "Ichi-Nyan", "a_fc10280d008d9749f3e5048af8d0f54f"],
    ["1498446412306714644", "Cherry Cream", "a_7cc34759ebc9a802f33d4feaa852d162"],
    ["1498446695510577243", "Bananabelle", "a_5ab3e4dd9aba6876c9eb858fa530505c"],
    ["1498446254072528926", "Berry Cute", "a_7a37ce9e5674681cb80476e6772f78ff"],
    ["1498446571140939860", "Clementina", "a_80b79cc42a0db76b02c45f080a44ceff"],
    ["1498447374496956567", "Lemonette", "a_cbe3d48e08e71e05c787f0952c59e02f"],
    ["1498447487348904087", "Strawbelline", "a_5a84fbea96f5b12798e7401c859884ce"],
    ["1498447602054598888", "Melonie", "a_d99bdd79bdb259ffa2777dfdab8e9d75"], ["1495805433405767680", "Cloud Nine", "a_c9a52215698a9b4b75bd6e9bdd14f8b1"],
    ["1495805817792761976", "Star Struck", "a_8cda4fb38c18ce7a3ccc513030148e24"],
    ["1495805987133849610", "Slow Burn", "a_29d98532a4aaa984c3000296548e4124"],
    ["1495806200468607117", "Story Time", "a_aea83b1702c0fd1ae17309be873856bb"], ["1493341414766018600", "Busy Bee", "a_06e1b28461422fc20d3b3d908cc0c8fb"],
    ["1493344973230440638", "Jar of Glowies", "a_f5957a07b90ded4cfe3c5aa499573bf0"],
    ["1493344745383002332", "Lil' Inchy", "a_c7935ecfee94ff0329fcaddc0c37d48d"],
    ["1493344853596180490", "Roly Poly Gang", "a_7d5e7264c04937c754d03acadf718d4f"],
    ["1488180278475227266", "Hello Kitty", "a_1ab42e495777eb9e8728a6c636b0a954"],
    ["1488243577019695174", "Cinnamoroll", "a_4786361f20944a2dfe2c55986ee79571"],
    ["1488242384113369300", "Pompompurin", "a_a16394f64b8d9fa38fa75078dc408689"], ["1488243999306416303", "Kuromi", "a_d6b900c052726061be62b8ff4278d135"],
    ["1488244167045021816", "My Melody", "a_35784f5c1ae9662eecddba177c0a21a3"], ["1488243796239061062", "Pochacco", "a_8dfc22a5f29064737dd2628b153da17a"],
    ["1488244261362340101", "LittleTwinStars", "a_bb6cedd7a96db71ac1e3eb5392f03a0b"],
    ["1488244383466651909", "Chococat", "a_ba85f37e87d48950a6cc7135c6302afb"], ["1488244507689484432", "Keroppi", "a_451ba8354eb5749a606c8a3a89970064"],
    ["1488244619144855712", "Tuxedosam", "a_ee77df4c2dc6f8aa9dc11aacc1effcd8"],
    ["1483885622770008075", "K-Heart (Base)", "a_aa8dcf830fe7026c422139055c58546c"],
    ["1483886987139223652", "K-Heart (Light)", "a_822a88eff13e6a4fd92adbeddaef0b09"],
    ["1483891150774472955", "K-Heart (Medium)", "a_06f33289f4817f3f0bdf57616de03972"],
    ["1483892085835960483", "K-Heart (Dark)", "a_33c6c7698c934d5dbce251e335b0f6af"],
    ["1483911783268876489", "Clappy Feet (Base)", "a_dce2396544ebe23aa6a5194c7d6cde94"],
    ["1483912153596559581", "Clappy Feet (Light) ( Light)", "a_d7bb0c65ce40703ad60b9e5e5771a517"],
    ["1483912356919513209", "Clappy Feet (Medium) ( Medium)", "a_1e12ebfc1231814580d0a7f378decd14"],
    ["1483912597710569612", "Clappy Feet (Dark) ( Dark)", "a_8492c096e2bcac583990d5906414fdde"],
    ["1483912918616510544", "Umm, Actually (Base)", "a_5cbb9718e2dfa11903327526d23eb0fd"],
    ["1483913244132245645", "Umm, Actually (Light) ( Light)", "a_298fa5dff77b0ff58a8930a51c1a44d4"],
    ["1483913889539166238", "Umm, Actually (Medium)", "a_33b66eaa0a21f1c160c6ed4d26904454"],
    ["1483914055201587200", "Umm, Actually (Dark)", "a_a627e71ba9d3e82772843690d853da94"],
    ["1483910072567468132", "Keyboard Warrior (Base)", "a_03df56ee300b381fdb1368609f1d921d"],
    ["1483910732298064123", "Keyboard Warrior (Light)", "a_ebba776b19d09b5ef48607ed858e9420"],
    ["1483910956647190558", "Keyboard Warrior (Medium)", "a_eedbccd3202dd82deb649ed3efd972ff"],
    ["1483911198394159284", "Keyboard Warrior (Dark)", "a_05efeddfdabe43daf215e19924e1b138"],
    ["1483914387235406097", "Slay (Base)", "a_853f18504364be844e95b4ad85e2a0f6"],
    ["1483914592080891984", "Slay (Light)", "a_cd841a9416a997069770395212f17b93"],
    ["1483914802634948670", "Slay (Medium)", "a_15a7d3608d2d16dda96118d314c1f107"],
    ["1483914997330608168", "Slay (Dark)", "a_660864ff7dd56109fbbae3d607f664ae"],
    ["1483915211428724806", "Cruisin' for a Bruisin' (Base)", "a_490c2310195e1403c68b73301f083929"],
    ["1483915448818073600", "Cruisin' for a Bruisin' (Light)", "a_e091aa2bdff020b60be22c794a3e66bd"],
    ["1483915623154188360", "Cruisin' for a Bruisin' (Medium)", "a_8012b964f7124bf0d35ccb573cfea98f"],
    ["1483915867468202125", "Cruisin' for a Bruisin' (Dark)", "a_a526d8dcab9c49a17c7d28244989b2fe"],
    ["1483916168787132477", "Seeing Stars (Base)", "a_f37320babca6e37d8392950cd1a9fc4c"],
    ["1486724373556629524", "Seeing Stars (Blue)", "a_ff85aecc3d7611da24364952db4b5c4e"],
    ["1486724374529839278", "Seeing Stars (Pink)", "a_faa80b24bf12f5878b47a89cb63dea7a"],
    ["1483911445136805999", "Food for Thought", "a_7864a49617b3524cf473adfd508aa651"],
    ["1483914238044143626", "Nani?!", "a_d3f20f04744b398451686b5229505fea"],
    ["1481386346429026374", "Spider-Man (No Logo)", "a_c287105aca00995ef6fb3eeb4187af5e"],
    ["1481384635886862397", "Spider-Man (Logo)", "a_024b0379f56da1e61a0480bf7e1080ca"],
    ["1481388474673139855", "Venom (No Logo) ( No Logo)", "a_a7e2ab61c12d84c8b538573f28d58ae0"],
    ["1481387347642810480", "Venom (Logo)", "a_537adf38d27721432f062cc9d913e2af"],
    ["1479186868187959358", "Lily of the Valley", "a_7b4b20ad6ec70d6ce19b8d9b8d930658"],
    ["1479187373639340103", "Butterfly Burst", "a_6aa12a372ac693ca3317505895e1302f"],
    ["1479187698768937010", "Cosmic Rainbow", "a_33488e986d50fcf1896b7d1abd2528fa"],
    ["1479187549367828692", "Dreamkeeper", "a_050cdfce960c0e124280d985f6d2675d"],
    ["1479187863756345384", "Dream Hop", "a_cd8c9673129b1a69a8d020f9ba3ca915"], ["1478147777237090365", "Lucky Era", "a_4a211dc1eb5003efe72cdb894b781e4c"],
    ["1471907727889399910", "Mickey Ear Headband", "a_2b7059990006501be98e7b32b18fceb1"],
    ["1471907883732963340", "Minnie Ear Headband", "a_9b4ce9be7dba0f46133d6e86302c8be9"],
    ["1471908095251841055", "Donald Headband", "a_edf5812af522ef3c1fb270ba742ac5fe"],
    ["1471908533908799609", "Daisy Headband", "a_3b8b9d80afc6a69a9e27f9b7ca856769"],
    ["1471908778516549683", "Goofy Ear Headband", "a_e6421b80146b787909e4accc4ab2c708"],
    ["1471909041541218426", "Pluto Hat", "a_13e5503db57a1c618428703c4b3b819d"],
    ["1466993897333985333", "Neon Glow (Kunzite)", "a_19b258f0d1bf320f024aa7f52d45d294"],
    ["1466993897333985331", "Neon Glow (Aquamarine)", "a_0bc6bde0df6b79ffa0dd1578803159c4"],
    ["1466993897333985337", "Neon Glow (Amethyst)", "a_820da11285b1a68ad94c18fd9dcf8ca8"],
    ["1466993897333985334", "Neon Glow (Peridot)", "a_d05a68eb98e2f78bfcd1fabec38c18ee"],
    ["1466993897333985335", "Neon Glow (Ruby)", "a_1715112ad6ccb34404e7987e0494acdf"],
    ["1466993897333985332", "Neon Glow (Emerald)", "a_12cdb182ffdf0c41d5dcaaa16bd12ac3"],
    ["1466993897333985336", "Neon Glow (Sapphire)", "a_53fd369e6fe06fbfbdc50c2ae88ba6b4"],
    ["1466990610429772004", "Drifting Glow (Twilight)", "a_9e48937d08b835051cdbd8f7455279d7"],
    ["1466990610429772003", "Drifting Glow (Sunset)", "a_205011b1e9e1b3538f8cc7c6ccba61b3"],
    ["1466990610429772002", "Drifting Glow (Radioactive)", "a_1583ef8a75264f55cdb6de7f1a8bea4d"],
    ["1466991494467555392", "Electric Aura (Thistle)", "a_95ba9ea95b05884a963c7a0a5f23c806"],
    ["1466991494467555391", "Electric Aura (Quartz)", "a_6f272deccc1cdebfb82a032a80af5564"],
    ["1466991494467555390", "Electric Aura (Icy)", "a_8aba2a2cd94462352e6b0030e7fe3b76"],
    ["1459194821095854121", "Sweetheart", "a_d5f07a18604fae78eff00fc17d1340e8"],
    ["1459194821121146982", "Heartbreaker", "a_4902a8c9c56b973c2bfaea1d9bec94f4"],
    ["1459194821154701513", "Angel Headphones", "a_a4179196f789185fd5c3f20b083f722a"],
    ["1459194821192450099", "Devil Headphones", "a_57db537880d86995153867c869ffd0cf"],
    ["1459194821221810319", "Hunny Bunnies", "a_1f2df17cd18e322d446dea49549dedf4"],
    ["1459194821255237723", "Lone Wolf", "a_322c506cac670b3fc9915c44d1bcbe47"],
    ["1459194821280530647", "Cutesy Bow", "a_9c204b3d6ddcb6e022247565414e61ba"],
    ["1459194821339250698", "Lil Stinker", "a_93df066652d9e76b9e467347c552facd"],
    ["1465516479469584506", "Horse Gallop", "a_f3f66df4b52afe89efc4a36e367ca582"],
    ["1465518481603563636", "Floral Wreath", "a_4ecf139a79f8ef0045e2346d2ce6e5b8"],
    ["1465518686222811188", "Hanging Lanterns", "a_22166be7fd3b6b851108eb93ca9200a9"],
    ["1465518993409441875", "Lucky Fortune", "a_3ac61a1b32d8946b7bf588e756b4d388"],
    ["1468420381982589115", "Game Day", "a_f848fe988616cb1ff07d605396a2fe23"], ["1468420103937724628", "Go Sports!", "a_a85473ceccd23284bcb832b3eacb59a1"],
    ["1462116613821305035", "Widow's Hat", "a_e9c6132833953ed868d9ae5e700fa37c"], ["1462116613846470656", "She-Bat", "a_641b0292e0c10bc8982ae1d7455309b4"],
    ["1462116613871636542", "He-Bat", "a_8a1a0be2e9cf1c344f020d16d6a8af72"],
    ["1462116613892608222", "Amethyst Choker", "a_1dbf2797d2eff3e588b03f059a144cf7"],
    ["1462116613921968128", "Victorian Lace", "a_ebd4c3664329839b8da5eaa9baa6c3e2"],
    ["1462116613632426014", "Dark Roses (Nightshade)", "a_f997880d666be69b7782bb377617b4fd"],
    ["1462116613645144185", "Dark Roses (Black)", "a_c7d0b92c2c06bbb3fed297b34a51d5e5"],
    ["1462116613653401775", "Dark Roses (White)", "a_6682092b74310f3d9cadb6ab53594ac4"],
    ["1462116613661786143", "Dark Roses (Blue)", "a_4bf82d1ef9225b7f032d286494b17a63"],
    ["1462116613674373345", "Fallen Angel (Nightshade)", "a_5889f65c4a28cdafc06847cc02790af1"],
    ["1462116613682757888", "Fallen Angel (Black)", "a_0559ecfc5e0d72ed1a2c5f1a6fd84558"],
    ["1462116613691281560", "Fallen Angel (White)", "a_b0e4807f3437fd951f7938e682bb7a0b"],
    ["1461062060094914735", "The Fool", "a_aa54739e05fcfa78e9f2649e6bbffa38"], ["1461062060120080384", "The Sun", "a_b537dd607dcd467f778f3ab352e26856"],
    ["1461062060141051946", "The Devil", "a_201b4c787a40613499928f068f0917f6"],
    ["1461062060161892589", "Temperance", "a_ac34c6cf7a245568910302e34eec7fe2"], ["1461062060182995116", "Death", "a_c1fba076919b76b5170df846d285117d"],
    ["1461062060208160778", "The Magician", "a_4cd2d8f48ca9762e036181bf14a52ac3"],
    ["1458472704192811088", "Cat Nap", "a_fb25c265c94739eb73a888b5e31db2d9"],
    ["1458472704222171347", "Panda Onesie", "a_40c7b83f44e4d7372d23dff5e3f4b827"],
    ["1458472704272498709", "Sleepy Seal", "a_8f1fd59ceeb03fc4327a756f509d5f4c"],
    ["1458472704306053202", "Cozy Blanket", "a_bbafeadabbb7b5405717caa794f371d1"],
    ["1458472704087818312", "Dream Waves (Blue)", "a_384d358573198a103bf13df2b7ed24c6"],
    ["1458472704096075816", "Dream Waves (Pink)", "a_2778152b82fc1fa72b55bb8076fe6f1b"],
    ["1458472704104599666", "Dream Waves (Purple)", "a_58eedb78f3d656fea424f97b000dbe16"],
    ["1458472704112984085", "Dream Waves (Green)", "a_c5cbb238e794a03ac7663685031fe528"],
    ["1458472704142217441", "Dream Waves (White)", "a_66f59e59cd3105767f32dfa675822d3e"],
    ["1458472704435945653", "Starlit", "a_f2267c3ad99c109859d15a592d7afe24"], ["1458472704469499965", "Star Drift", "a_3eb367009b1ef2b2c698b41ec2a54ebd"],
    ["1447654090640330763", "Aries", "a_6ce16e08392fd882eef1b568f3c4d3d3"], ["1447654090711634061", "Taurus", "a_72bc8fd7cc13f75bc62723631946c755"],
    ["1447654090791325738", "Gemini", "a_0c85fd9105bb69d0df8f4171c2a20f96"], ["1447654090862628874", "Cancer", "a_f182a1a024661ea391e0a7b6bb3eeec1"],
    ["1447654091005235352", "Leo", "a_9b622248170b1c9a82bb07eb6fa9a3f9"], ["1447654091072344195", "Virgo", "a_5ca56536445fc7ca06d127be95975091"],
    ["1447654091147841646", "Libra", "a_465e9e3086c9de65c5bcee2859579454"], ["1447654091219144725", "Scorpio", "a_6fbae3b212f21f50c242934b463d090d"],
    ["1447654091286253660", "Sagittarius", "a_d7634185acdee36579be8ac5fc6e2ba2"],
    ["1447654091365945405", "Capricorn", "a_12cd10a55164c82a0ee235a9713e44c9"], ["1447654091437248634", "Aquarius", "a_af21a730b99ed414e520decfea99aa79"],
    ["1447654091550494791", "Pisces", "a_ccd03d145c6fcd94d189a7c534054de2"],
    ["1447609132763975690", "Pandoran Seas", "a_d2bf761ee4331af2b64ff9294ecf229f"],
    ["1447609132889673738", "Nightwraith", "a_9eaaf9cd10824e3856b65e85b490c056"],
    ["1447609132860313671", "Playful Ilu", "a_c2ec946198832c80b4c79f9be601d600"],
    ["1447609132935938240", "The Wind Traders", "a_718ff5ab6804a14ccca4cf2f95de0e4e"],
    ["1447609132965298278", "Woodsprites", "a_a53c1f92a2a6eeb44a1a5903706d95d5"],
    ["1447609132986138698", "Hallelujah Mountains", "a_fe187e3369c4f3c37774b06df6a6b684"],
    ["1432550258147328050", "Moon (Blood)", "a_2b4b5a191f89c65d042f15e854129822"],
    ["1432550258126229565", "Moon (Dusk)", "a_7e68c00aa5c50a066b4eb66209204315"],
    ["1432550258134487124", "Moon (Amethyst)", "a_7dceacb95c9569bd3a0d4ce69c549474"],
    ["1432550258155720704", "Moon (Blue)", "a_fec887e27568cf62cc5ca44253eace73"],
    ["1432550258168299651", "Planetary (Amethyst)", "a_9034e8f9670d1d1bb773cebba4ecf6ce"],
    ["1432550258176692346", "Planetary (Strawberry)", "a_b35cffbe28968c2f1e02179013e32159"],
    ["1432550258184818808", "Planetary (Blueberry)", "a_671c4fcfb8d06e05fec00b061c720f7d"],
    ["1432550258201858118", "Comets (Blue)", "a_40a4fe6585a6751fab66e6a903cdd100"],
    ["1432550258209984553", "Comets (Amethyst)", "a_a7d990fd457aea8e8d2e78b17183454a"],
    ["1432550258218631229", "Comets (Rose)", "a_dc8b4ab348e5194ecff454095ea2df38"],
    ["1432550258227023904", "Comets (Dusk)", "a_dc061a688308084bf118d312264f5ced"],
    ["1432550258730078258", "Solar Flare", "a_6d16abde318608c1359b4da8d74c6f6c"],
    ["1432550258239602810", "Twilight (Blue)", "a_77d421d4d94b180107904a5285050b1e"],
    ["1432550258247995533", "Twilight (Dusk)", "a_26f13552ff23d9d5b3204d1934245764"],
    ["1432550258256121966", "Twilight (Amethyst)", "a_17e170cd07a325877152cc0ae31c3219"],
    ["1432550258264768573", "Twilight (Beryl)", "a_8eec6d2e73acee219217e2d3da4af753"],
    ["1432550258839392376", "Twilight (Fuchsia)", "a_60454ed2a46ab66c748fdd13adef7a0a"],
    ["1432550258294132759", "Constellations (Amethyst)", "a_b769654afe8c338f9ac49efed411d7e5"],
    ["1432550258302386216", "Constellations (Beryl)", "a_7fe8d14e27ca87799a1ab57459bd34e2"],
    ["1432550258306711675", "Constellations (Dusk)", "a_1fe04bd32b70263448ebb1d8ad7d7c84"],
    ["1432550258340270151", "Constellations (Fuchsia)", "a_9cbbcd90367cc4ebe9f8f5212b277c8d"],
    ["1432550258944114839", "Nova Surge", "a_4de862a4b8672926f52f3fe81222c771"],
    ["1437881613965983775", "Light Cycle Wheel", "a_8347b81dd7675b8c3e3a23784d6ea45b"],
    ["1437881613991149608", "Hologram Disc", "a_49cea1879c6beda16a4bb533c02fc855"],
    ["1437881614016315482", "Legacy Disc", "a_320d756bde802491a515ea92fe0f9eb0"],
    ["1437881614037287113", "Ares Disc", "a_a148fce47e58a1102f4256d045fa498e"],
    ["1437881614062452838", "Super Recognizer", "a_37f1f38d67d1c37a72c34fba860a537e"],
    ["1437881614087618601", "Encom Grid", "a_619709245f183104d9a4021a9b923146"],
    ["1437881614116978809", "Light Cycles", "a_546e82386035d3f85adb61006f84bfb9"],
    ["1428438924589662298", "Yuji's Black Flash", "a_e27ca3c6b6846cdc0ea84f13ad6c4812"],
    ["1428438924619022436", "Satoru's Unlimited Void", "a_e018d593f1b7da324878339a50e23f36"],
    ["1428438924669358120", "Sukuna's Slashes", "a_d7cf411174a2bb037544c8517fbafa66"],
    ["1428438924698718268", "Yuji Itadori", "a_74740dc815fc82d02ac15ea9d45d9728"],
    ["1428438924728078436", "Megumi Fushiguro", "a_dd9e73105efdf9f368ae5a34b5162099"],
    ["1428438924757438666", "Nobara Kugisaki", "a_db1eafb48828e7da17f9d4b60e88e7e0"],
    ["1428438924790992946", "Satoru Gojo", "a_72cd1f8cc950bac7baee3e1bce230e6b"],
    ["1428438924820353184", "Kento Nanami", "a_d819571a6314a76a9e59f0ad3a5a79fc"],
    ["1428438924853907596", "Ryomen Sukuna", "a_262d0bcf225c635d0b35afe7ef011685"],
    ["1428438924883267715", "Mahito", "a_c6c0ece899076299a0cd7c879276a31a"], ["1428438924912627853", "Suguru Geto", "a_7960712f106f1b5594743f87d25c69a5"],
    ["1420045362965512212", "Forest Frolic", "a_c58ae523fd779d4dad0a49183a5105f1"],
    ["1420045362990678117", "Cozy Deer", "a_e041a91225a79653be7e6865fc5e60a6"],
    ["1420045363020038144", "A Real Fungi", "a_d34c0f51a48472baf6d63a84a9117f7f"],
    ["1420045363049398282", "Lover Girl Autumn", "a_22db6b911f5ad54f3939d665fe2a88cc"],
    ["1420045363087151175", "Autumn Foliage", "a_fc02e20ceb188461d1944825d2b3bfb3"],
    ["1420045363112312885", "Hoppy Boi", "a_e22efcfce93b573d94278f00967d1f5e"],
    ["1420225379246805012", "Lights, Camera, Action! (Orange)", "a_8d31b6b853913a2811916a2d8678b747"],
    ["1420225379272232990", "Lights, Camera, Action! (Teal)", "a_b624b9455362c4e62041ad1b2830c43b"],
    ["1412514944624230560", "I'm Dancin'!", "a_e48505784277211beeb09c9b98a7cff2"],
    ["1412514944645201980", "Finger Gun", "a_e834d37eb529f560736a83a01bbf4c2a"],
    ["1412514944670367754", "Bandit Mask", "a_3f7f75e0f33fc427ad5ca2230e2fca15"],
    ["1412514944687145202", "Mad Moxxi", "a_3f5827887a00d063a133ab8da760bb8b"], ["1412514944712310854", "Elpis", "a_92f3a8065b43ecef6122b77ee11b5f68"],
    ["1412514944737476619", "Loot Lightshow", "a_a52ebc917ecea3a79eb0228402b788b3"],
    ["1409898407769673900", "Lunar Flowers", "a_65ab42be2fb75f90282cbee2506e384c"],
    ["1409898407799160963", "Starlight Tiara", "a_55393fb776ecc721bc551823d4ea52df"],
    ["1409898407828520990", "Astral Aura", "a_6283377ab3c9b70accb1d24c06a2054a"],
    ["1409898407849365565", "Luna Moths", "a_54744b172ca901713390a1a6db472ba9"],
    ["1409898407874531328", "Moonlit Charms", "a_34f162fc767aeb087d8d54a6f1ce697b"],
    ["1409898407895503061", "Liquid Moon", "a_c0393b6cc00148f32c5015d1417ca12c"],
    ["1404558257065824347", "Terrarium", "a_aa37086d07edb37c3b9dbf6c1dd3b4ba"], ["1404558257095184466", "Mushcaps", "a_a6374316855a3b2380d72cb096fa0103"],
    ["1404558257120612463", "Blossomburst", "a_b37f7fd36063e08bc29a56044b7161f4"],
    ["1404558257149710388", "Greenhouse Cat", "a_0f40021e5de1f2d71c30bfe6b2f4f647"],
    ["1404558257174876300", "Rainy Canopy", "a_25d3860e5fef3a3cfde4b89f411266fd"],
    ["1404558257195847830", "Snowdrops", "a_aa9afff2fe5c63067cad2e90d27daac6"],
    ["1402472280239509664", "Neon Cat Hoodie (Original)", "a_e87f540de155224ae20679fbb250951e"],
    ["1402472280440832041", "Neon Cat Hoodie (Blue)", "a_6c95060374323ce9b50b1630e6d44348"],
    ["1402472280457609308", "Neon Cat Hoodie (Pink)", "a_e1e9cd6fc7448acfe0fbf2829681e281"],
    ["1402472280478580767", "Neon Cat Hoodie (Black) (Silver)", "a_a41b03990d296e4ebb25ac0332e6b893"],
    ["1402472280499552306", "Neon Decora Hair", "a_f3637655ae2af0c4507379ce7523ed0b"],
    ["1402472280289968218", "Neon Spike Choker (Original)", "a_c994d7f03bc1af3d6e9d0cf5cc065d8d"],
    ["1402472280537305180", "Neon Spike Choker (Black) (Silver)", "a_8d72b37d1040134935b75d73611eb020"],
    ["1402472280575180922", "Mischievous Kitties (Original)", "a_c267faa7eccd8517681a2a02d4d9957f"],
    ["1402472280327585833", "Mischievous Kitties (Hearts)", "a_d22ff89e74ed6b55d972ed9922491bf1"],
    ["1402472280596152340", "Mischievous Kitties (Blue)", "a_e08b43c436272bc2c1e6ae85e71ab884"],
    ["1402472280617123991", "Skully Charms", "a_f783b451f252c5e34143898e97a8e585"],
    ["1402472280642289775", "Rawr xD", "a_b9f89cd88eabf437777bf35f55e6126f"], ["1427463138634109026", "Magic Mists", "a_75348082d14b5097708444fca20a09e0"],
    ["1427463138634109027", "Infinite Swirl", "a_f824f7f3d04732ce5e2ff0f3f05d1937"],
    ["1332505467980873728", "Pondering Portal", "a_9532e6bc08133eb1401c654a4f1a800e"],
    ["1395905165738905691", "The Thing", "a_5854d3e3520f7a06376010d1bfbd3db1"],
    ["1395905165764071454", "Invisible Woman", "a_e22f8023a51155d8d47012797f20d98c"],
    ["1395905165789237278", "Mister Fantastic", "a_6042e1dae9c22c3b4e9780c7784f6272"],
    ["1395905165818597428", "Human Torch", "a_090de51bd780437b83ea95af64e3a20d"],
    ["1395905165839569179", "Silver Surfer", "a_75567bd9b6400f337d033428b24938a4"],
    ["1395905165869187102", "The Fantastic Four", "a_80cbe054d728a2ad8fa6ec22c2a1e637"],
    ["1394404301119422606", "Spirit Blossom Zed", "a_04816020a1fcdcecb301fe7c29956a32"],
    ["1394404301140525096", "Spirit Blossom Springs Sett", "a_8f1c8cc41169bbba6482f506df2f10c4"],
    ["1394404301161496908", "Spirit Blossom Morgana", "a_b37c73c8507963c8c02a6b70e61baa43"],
    ["1394404301186662450", "Spirit Blossom Karma", "a_e2f841b0c3aa46b53d10eb600860c96c"],
    ["1394404301211828324", "Spirit Blossom Springs", "a_6357695ea5c6a07227ec4ac36477f36c"],
    ["1394404301232799868", "Spirit Blossom Springs Ahri", "a_1f45ab29de170384897738fb5585975e"],
    ["1394404301253771377", "Yunara", "a_6f59e75226ea65207068cf672c35b023"],
    ["1387888352614809600", "Cameraman Glitch", "a_94a16134be03f8e69fe139bac04ba87f"],
    ["1387888352564478063", "Speakerwoman", "a_ce06c8fa2e922e198c0d5af1d26f84b3"],
    ["1387888352589643896", "TV Woman", "a_bc5fab227faa8e924ec12934e1c3dd2a"], ["1387888352660947104", "G-Toilet", "a_0c5ed199312f3fe12f1ca2eba2ec9356"],
    ["1387888352639975484", "Juggernaut Astro", "a_f0f1b123ede61c1ea4a3329af6eedaef"],
    ["1387888352539312288", "Skibidi Toilet", "a_764c32ea9eb11a78306da97918922f53"],
    ["1385050947834613820", "a duck", "a_1ffd338bf104b616ea5774244e46dbf6"], ["1385050947855716503", "Bubble", "a_8bb33310339200d8d40024583ed95d4a"],
    ["1385050947792801852", "Sunflowers", "a_9ac0f841265e8ad6d5c31792aff69225"],
    ["1385050947767505106", "Sippy Juice", "a_9c21990636fe5d524f9e5ddd7ee2eb43"],
    ["1385050947813773362", "Beach Hat", "a_c4daf909b5197aa6048b451a2476ebab"], ["1385050947876556981", "Fireflies", "a_476b0b9a8d26b8693c65b401f17a9f2d"],
    ["1293373563184877618", "Violet Dice", "a_94191be95bb9c471ff17644f3639eb6d"],
    ["1293373563210043442", "Azure Dice", "a_f8ffeba6f389d1475c8794ca88b59785"],
    ["1293373563239272458", "Green Gelatinous Cube", "a_66604bb5c9351541f30c20a4e78c239c"],
    ["1293373563264569416", "Blue Gelatinous Cube", "a_b6b12e8efc35001b4b50593dca937332"],
    ["1293373563302318110", "Owlbear Cub (Original)", "a_3c5743cedcb72131c58278278a97c143"],
    ["1293373563327483984", "Snowy Owlbear Cub", "a_54e28505a2ec1052857e15fa9d07ca4f"],
    ["1293373563352649961", "Baby Displacer Beast", "a_a842a9cf76fdaf91a6354937b31ecdef"],
    ["1366494385537028208", "Bonsai", "a_3513b3b45624e47a4855f6951eea484d"], ["1366494385562193961", "Sakura City", "a_7b3552536d367435c8fe7bfce8060b89"],
    ["1366494385583165630", "Hologram Dragon", "a_94febf08c37b21ee5ed92c49ef98bf00"],
    ["1366494385608331304", "Cyber Katana", "a_a19b7e105ab06eb1f366a3db6d5651fa"], ["1366494385629298768", "O.N.I", "a_e88c3924d8b9b2ba0dac900a39838a32"],
    ["1366494385650274315", "Jingasa", "a_70fddceac8bedb9bb317d6891e5521cd"], ["1379220458984968202", "White Mana", "a_3bc2102f59a5b25882200da18b4e7b12"],
    ["1379220459005939773", "Blue Mana", "a_e7809827e164edde3406af9b9067138d"],
    ["1379220459026911342", "Black Mana", "a_8464c412fa5d11184e90540413d5752b"], ["1379220459047882776", "Red Mana", "a_c5692ec4f3d1ead985510fff1e4802c7"],
    ["1379220459068854355", "Green Mana", "a_fcb35ee1a73fd3ce46d2cff993afb48e"],
    ["1373015260356935744", "Izuku Midoriya", "a_218a429c396bd5c924d70c0c1358db39"],
    ["1373015260377907393", "Katsuki Bakugo", "a_47b3f88e17a2d43a318a5142dc3d788d"],
    ["1373015260407267388", "Ochaco Uraraka", "a_f02912fdcaf063325450b0122d8e4e38"],
    ["1373015260428238869", "Shoto Todoroki", "a_9e815a5c371894d0ce5a15fba9cf999a"],
    ["1373015260449210368", "Endeavor", "a_52d234402be84e0f880acaca2ab25c06"], ["1373015260465987705", "Hawks", "a_52fd31296f501c7875bd09b0c379c2dd"],
    ["1373015260486959204", "All Might", "a_cdf52fcac4fec25c759dd493a6f67b94"],
    ["1373015260507930664", "Tomura Shigaraki", "a_3af2ad1b0eb074a2a1691a48a710555a"],
    ["1369434230605615225", "Dewdrop", "a_d5bbba33a9471255027f590d671ea0ef"],
    ["1369434230630780958", "Happy Harvest", "a_cffaa50ce82fa79b09e2e0078e8b18bb"],
    ["1369434230651752469", "Gone Fishin'", "a_cec06be6560073121dc9e0bfd9cb536f"],
    ["1369434230672588820", "Sleepy Bee", "a_8de95a1173704216bf5f6ce7f1221bcf"],
    ["1369434230693695628", "Baker Bear", "a_1953da70cb693d9a27178eca180f8cb5"],
    ["1369434230542827541", "Shroomling (Red)", "a_a4ab0ff68e61e6508bf325b09cb1e8dd"],
    ["1369434230727381052", "Shroomling (Brown)", "a_fc6456f27996897fbde8afdf5e31ed3f"],
    ["1369434230744158340", "Shroomling (Blue)", "a_30f9713ce9c884b996302d64ac8035f7"],
    ["1369434230781906944", "Shroomling (Purple)", "a_6870198ce1bf23a6e1e4d91295cf5bf8"],
    ["1369434230798422187", "Shroomling (Pink)", "a_eab9ba78a42b778003379a42e1b93e53"],
    ["1369434230567731210", "Hammy (Purple)", "a_71c5b605d5bf95fc43e5335fd760c482"],
    ["1369434230832234656", "Hammy (Blue)", "a_6367382c9520e08b6343a691ee27fc14"],
    ["1369434230853075014", "Hammy (Pink)", "a_c4c43d3e44c2dfaf17629849311eec38"],
    ["1369434230874177537", "Hammy (Green)", "a_b978e797357c1a14439f4154740e723a"],
    ["1365410895903330414", "Lightsabers (Blue and Red)", "a_e90a90b63d6ea4d40283bbc19b98a153"],
    ["1365410896008188115", "Lightsabers (Green and Red)", "a_1cbe627a7afa31cf166a7395ab454d3d"],
    ["1365410896029159607", "R2-D2 on Tatooine", "a_cb8bbe431a4c3b88c11096ff8b46907a"],
    ["1365410896054325288", "Curious BB-8", "a_d24449b1314d7df967b15705fa34b07e"],
    ["1365410896075296848", "Yoda on Dagobah", "a_19e053e58025f79b2d5fbb0b891408f1"],
    ["1365410896096268368", "Millennium Falcon Hyperdrive", "a_305fc9222776843327e6d91d2146eb3c"],
    ["1365410896117239919", "Space Battle", "a_81468ad7bd35e0017db82ea35ab63ecb"], ["1357589632480579665", "Copium", "a_17208e22d55ca02e33df1f0f500407f5"],
    ["1357589632514134107", "Trash", "a_9450b11728cd18bf686d45513559ddb1"], ["1357589632535105666", "Grass Toucher", "a_f0199d0589214667224d95fe24ce0106"],
    ["1357589632388304956", "Press F (Black)", "a_fbbdd5565db1c91d95804f7df0074c5a"],
    ["1357589632401018950", "Press F (White)", "a_2e158540cee034330f665860cd948891"],
    ["1357589632581374042", "Git Gud", "a_c48b135704ecb5c88f2f71f6c8bcce2f"], ["1357589632602345583", "GGEZ", "a_74b6491cb73d2be5c1f20374ccb399a8"],
    ["1357589632623317114", "Questionable", "a_68257352645ca6367a8594a91dd2f790"],
    ["1354894010522800158", "Berry Bunny", "a_b70f0a0cecf3097eae17a8f7d8c659a8"],
    ["1354894010484789329", "Mochi Bunny (Pink)", "a_5a52022f86ac469d0f4c898fc6ebc1c8"],
    ["1354894010493309008", "Mochi Bunny (Blue)", "a_03a466899bcf0dedfd5a26fe50944c8b"],
    ["1354894010602361124", "Nibbles", "a_c7febbc41e0673e42f79a79078701660"], ["1354894010623197534", "Donut Cow", "a_45635c94cd1dfa196f9711c01cbd7df8"],
    ["1354894010648363029", "Donut Cat", "a_026b2d22a4a39b7b00c622771ec9b1be"],
    ["1354894010669469917", "Donut Bear", "a_b3c43599032979c61ca6edc5912b77e3"],
    ["1354894010690306149", "Bread Doggy", "a_0cc586e65b3cd90c27c42477ede2cc97"],
    ["1354894010715471974", "Ice Cream Frog", "a_4945e17c8ddf8ca470e505c07f191400"],
    ["1354894010736443533", "Jelly Bear", "a_f0d55a858c3ceb5d082b3e6a7d2a8fea"],
    ["1352407446282440704", "Nom Kitty", "a_b524fa5c3f80fbea3865a5d130ab5aef"], ["1352407446303412304", "Egg", "a_0e50ebc16aa67676687222d0b9b51eb2"],
    ["1352407446328578078", "Chicken Nugget", "a_a10e6d86819ba0ebdade391d042dd2f5"],
    ["1352407446349549638", "Toilet Lid", "a_1e69b40cf0f52b68c511070dd7a29f34"],
    ["1352407446370648166", "Feeling Cute", "a_4774e1f97ebd4a8cc8f71668f3b418e4"],
    ["1352407446391492660", "Buffering...", "a_780cd1b7e878dce85d20c7ee495a86fe"],
    ["1343751620965564426", "Starlight Whales", "a_fb1fab5c0a30f0a89a7cd5fad873c6f0"],
    ["1343751617303805983", "Head In the Clouds (Original)", "a_670b722e56740d11d1e6fe55b8094013"],
    ["1343751617312329809", "Head In the Clouds (Sunset)", "a_c7cb6d519c977e7bb063325b7f2c06b3"],
    ["1343751617328975954", "Mirage (Original)", "a_6d99f670de3fcee669660fe262e896ea"],
    ["1343751617337491516", "Mirage (Void)", "a_f7dcc7b9b55715880755e24ff440f241"],
    ["1343751617345749012", "Mirage (Twilight)", "a_a0ff7f9be49be57356dd3cf0d9c02605"],
    ["1343751617362661526", "Mirage (Nightshade)", "a_1e929fcc6a6a5193d17f016d4c97746e"],
    ["1343751617379307653", "Lava Blobs (Original)", "a_462b0bddc07dd495765fe12abe8b077f"],
    ["1343751617392152637", "Lava Blobs (Pink)", "a_42542132737a376ac948187f3d1b413e"],
    ["1343751617400279181", "Lava Blobs (Blue)", "a_3cb645e940dd6a660fc2fd1482ba29d2"],
    ["1343751617404604527", "Lava Blobs (Slime)", "a_d9d4406278f52fb98a08bafe857bfce9"],
    ["1343751621146054727", "Luminescent Lotus", "a_c9761eb6d77eef5d4f10deb6ab4a3d87"],
    ["1343751621175148645", "Woolgathering", "a_c150c7d7331442961a42d4d580860525"],
    ["1341506443567693824", "Cat Onesie (Black)", "a_9661cf3296ac236d8815e3f5b809a467"],
    ["1341506443555110912", "Cat Onesie (Original)", "a_d23647f13e9b090dd17f67a31a93bf30"],
    ["1341506443563499520", "Cat Onesie (Pink)", "a_9bcb2ac65d168641ba962e563500768d"],
    ["1341506443580276736", "Shy (Original)", "a_6b793a5f7e4e15eea6b10a4fde448511"],
    ["1341506443584471040", "Shy (In Love)", "a_dd33e9a7cd5056887d5f888c4daf2011"],
    ["1341506444150702080", "Rumbling", "a_df5442048d7d5b8b8906f3a9cd93f0ab"],
    ["1341506444188450816", "Magical Girl", "a_45f7f9975255971b197d34d77fb50ede"],
    ["1341506444209422336", "Sakura Scholar", "a_e0a2df84cf7eb8e098a13e37ec9027c1"],
    ["1341506444230393856", "Sushi Roll", "a_44045ae47175eaca4ed1b4d889b62b27"],
    ["1341506443597053952", "Ramen Bowl (Original)", "a_001e956faa73bd0410c455234c62818f"],
    ["1341506443605442560", "Ramen Bowl (Toppings)", "a_7e6e07bf3d855512a30c593647cc2c24"],
    ["1144308439720394944", "Angry (Original)", "a_3c97a2d37f433a7913a1c7b7a735d000"],
    ["1341506443613831168", "Angry (Pink)", "a_ab6beffdbc7e82cd59af53b845f13a3c"],
    ["1341506443622219776", "Angry (Yellow)", "a_68b7b386edeecdfd029537a2a04b1f94"],
    ["1154896005045694555", "Radiating Energy (Original)", "a_c7e1751e8122f1b475cb3006966fb28c"],
    ["1341506443630608384", "Radiating Energy (Yellow)", "a_39fa45dc828d5def2ba160786f1e6a17"],
    ["1341506443647385601", "Radiating Energy (Blue)", "a_f7e6e3ba47bf54880bf601735d5fb9bf"],
    ["1144307257807491094", "Sweat Drops (Original)", "a_55c9d0354290afa8b7fe47ea9bd7dbcf"],
    ["1341506443659968512", "Sweat Drops (Cyan)", "a_29662829c08c8d55d1614a24fff424cc"],
    ["1341506443664162817", "Sweat Drops (Pink)", "a_cdf44382c06a966856ff7bf39709e112"],
    ["1212570343567261736", "Heartbloom (Original)", "a_3e1fc3c7ee2e34e8176f4737427e8f4f"],
    ["1341506443777409024", "Heartbloom (Purple)", "a_28455bc12c3d5ad1366b5664b6c0a8f1"],
    ["1341506443781603328", "Heartbloom (Blue)", "a_03a963c521600ab53743ded9192ff7a2"],
    ["1341506443789991936", "Heartbloom (Yellow)", "a_82f40a8aef9954686361c14f7be8dc7e"],
    ["1341506443794186240", "Heartbloom (Green)", "a_76f0dc77cdedbd10b414524f532b5a39"],
    ["1144305233707671573", "Soul Leaving Body (Original)", "a_c3c09bd122898be35093d0d59850f627"],
    ["1341506443685134336", "Soul Leaving Body (Blue)", "a_d2c6b0dd0dc111ebc65a00ff5689f264"],
    ["1212581147675205652", "Rage (Original)", "a_a0db4314b8cc271c8f472357aa895005"],
    ["1341506443894849536", "Rage (Green)", "a_10bc8f6254f42a31f4ca4d050642276f"],
    ["1341506443899043840", "Rage (Blue)", "a_c6af9ac54288679a367cf31fa8c9dc85"],
    ["1341506443903238144", "Rage (Purple)", "a_8171acd15128572f5a57cdb843129db7"],
    ["1341506443911626752", "Rage (Red)", "a_e1b081af92aceb5c01bf3e0be12a06cf"],
    ["1144307629225672846", "Starry Eyed (Original)", "a_d72066b8cecbadd9fc951913ebcc384f"],
    ["1341506443693522944", "Starry Eyed (Green)", "a_e5cb3319ac7a76b5475df5023e8417f9"],
    ["1341506443701911552", "Starry Eyed (Pink)", "a_e670cec95baf5e8d265f5c1e456f0441"],
    ["1144308196723408958", "Shocked (Original)", "a_b98e8b204d59882fb7f9f7c86922c0bf"],
    ["1341506443714494464", "Shocked (Green)", "a_1246b14cec8a88efb5c9d0c36b61517e"],
    ["1341506443718688768", "Shocked (Yellow)", "a_39a8e4c88e4cfe08d0b7698d44e1b481"],
    ["1144307957425778779", "In Love (Original)", "a_8ffa2ba9bff18e96b76c2e66fd0d7fa3"],
    ["1341506443731271680", "In Love (Blue)", "a_9bc2d1a429fa94be2a3c97a0851251a0"],
    ["1341506443735465984", "In Love (Green)", "a_7910f3775d7e2d8ee9f5eb6b5305ae1e"],
    ["1212569856189407352", "Ki Energy (Original)", "a_f3af281c65cf0cf590e9e1f59e9c6cf6"],
    ["1341506443748048896", "Ki Energy (Green)", "a_ec414bdc7349060e321e6c652698c7d8"],
    ["1341506443756437504", "Ki Energy (Cyan)", "a_822418ac4fa2e8999b212213e94319be"],
    ["1341506443760631808", "Ki Energy (Blue)", "a_0a82ec8338d1769070a94ec6e3b781c9"],
    ["1341506443764826112", "Ki Energy (Fuchsia)", "a_efcf3944998d872107f00169bbe1c840"],
    ["1212581390936178768", "In Tears (Original)", "a_4cc97277177b166fd7d4af3bdb370815"],
    ["1341506443836129280", "In Tears (Purple)", "a_c0fa0747897f881f86a58a491a898121"],
    ["1341506443840323584", "In Tears (Pink)", "a_b3cfc814d50a94cb00bc51a22a053700"],
    ["1341506443844517889", "In Tears (Yellow)", "a_18b5f947a8b9aadc81fc1c53a6b4623d"],
    ["1341506443852906496", "In Tears (Green)", "a_16376210bab027cb709ccd76a40c63ef"],
    ["1212570596970467378", "Dismay (Original)", "a_51d3bb502109eec26c76386ec980bc8b"],
    ["1341506443806769152", "Dismay (Purple)", "a_2d0ef5f1355b9485fbfdfdf005ea6e4e"],
    ["1341506443810963456", "Dismay (Pink)", "a_853f81130a3f71ce88e9ccb0c7e007a6"],
    ["1341506443819352064", "Dismay (Yellow)", "a_17555ff8ea138e0d33008c71a38ec323"],
    ["1341506443823546368", "Dismay (Green)", "a_e3407c4809cd63ed30f9a6c12fbebd3e"],
    ["1212569433839636530", "Cat Ears (Original)", "a_c3cffc19e9784f7d0b005eecdf1b566e"],
    ["1341506443865489408", "Cat Ears (Yellow)", "a_509a32a45886043d8a9c67474de95d2f"],
    ["1341506443869683712", "Cat Ears (Green)", "a_aabe60c46a0765330590e42317eaad5f"],
    ["1341506443878072320", "Cat Ears (Blue)", "a_bf1155bd358f633bd9be3f90a1e6a27c"],
    ["1341506443882266624", "Cat Ears (Purple)", "a_4539f720c2c576feca9de41b8dc413e8"],
    ["1333866045198565377", "Rose Bearer (Pink)", "a_555ad9b90a13534180b9274d013e3651"],
    ["1333866045219536906", "Rose Bearer (Blue)", "a_7e494f3ca5859c59b7f07eee4facffd9"],
    ["1333866045236314327", "Angel", "a_c86b11a49bb8057ce9c974a6f7ad658a"], ["1333866045261480007", "Devil", "a_b4dcf63b6af2e20cba91af61c0e3a8a7"],
    ["1333866045282451527", "Aim for Love", "a_e60cc4d7f4d8a6e79dd8cc67d2b13d6c"],
    ["1333866045303423026", "Lovestruck", "a_7f44d538ec830f479605f7bf8720afda"],
    ["1333866045324394547", "Ring of Roses (Red)", "a_7fecc9d20cbbf54644c9a532f7db4664"],
    ["1333866045345366136", "Ring of Roses (Blue)", "a_06cb5a74ff1bf68e72c013d31270ed7b"],
    ["1333866045370531921", "Heartstrings (Red)", "a_63a69109db554a66764cbe61c6e556ef"],
    ["1333866045391503463", "Heartstrings (Blue)", "a_42cc3fe7133523096466102e7a222003"],
    ["1333278032768536596", "Gold Laurel Wreath", "a_fcb0de14da228879b455f1f1d3919749"],
    ["1333278032789635082", "Golden Hex", "a_ccee9031d66bc0f2d7ed0c6178d01784"],
    ["1333278032814673940", "Terrain Tiles", "a_9d95e36bc282523fddc63d31a8d01091"],
    ["1333278032835645450", "Hex Tiles", "a_8dddba8c2a9704a943bb7020a3d0a418"],
    ["1333278032852549705", "City Walls", "a_a4e8e02dbbba6889428c744df7aa5a81"],
    ["1333278032877715467", "Next Turn Button", "a_2b95e7a4951a1a092e7870bf1d456262"],
    ["1329609528525979658", "Snake's Hug", "a_d859cee893cffd5dd0fa17a6caea44e0"],
    ["1329609528546693170", "Lotus Flower", "a_2e55d644e11acb6253dfa422eff16dfd"],
    ["1329609528571858975", "Red Lantern", "a_9e16d86b2887eb2a3bed36a5b8876935"],
    ["1202070083816661043", "Fan Flourish", "a_9d2ff9685be0c668ef6990b0035fac17"],
    ["1202073882111266846", "Lunar Lanterns", "a_63b29ec5b1ea6bb01c2251049838d822"],
    ["1202073775840178206", "Firecrackers", "a_0f4f1b40921ce680b60007e94427d1f2"],
    ["1202073975178665984", "Dragon's Smile", "a_445566ed965b2c1632a5b45c92f32d11"],
    ["1202445890909110323", "Lucky Envelopes", "a_1b1df0ae8c2d34afd85da5c22a0d761a"],
    ["1202074101343322184", "Koi Pond", "a_50b440810b1bbd89f6284f36d40ad0af"],
    ["1326333074040164472", "Steampunk Cat Ears", "a_1acbe609daec21fa5b866df9e5a42cb7"],
    ["1326333074061135992", "Mech Flora", "a_459cf2afde41f01559a4a4204ab81767"],
    ["1326333074082107483", "Bowler Hat", "a_a67833d0f3138d7dcdee98c39eae33d7"],
    ["1326333074103078973", "Brass Beats", "a_bfaeda83edb41e78250eedc71bed31fc"],
    ["1326333074132176916", "Timekeeper's Clock", "a_f1c60c026aa89971e360ba88643d92c0"],
    ["1326333074153410650", "Flux Alchemy", "a_d8d93c7a53c0dd07a4074b745210434d"],
    ["1324454240781074513", "Magic Portal (Purple)", "a_72d1fd7c47cc7a98c8f64d175773344b"],
    ["1324454240806109284", "Magic Portal (Blue)", "a_98cf94e029ac79c5b377413d1a2bd82f"],
    ["1324454240839663708", "Fairy Sprites (Pink)", "a_f438bb9b2f25ac55058fc169ecc8096e"],
    ["1324454240860766340", "Fairy Sprites (Blue)", "a_57587eee08d2709588773fb20401fe5f"],
    ["1144046002110738634", "Fairy Sprites (Yellow)", "a_fe3c76cac2adf426832a7e495e8329d3"],
    ["1324454240885932242", "Crystal Ball (Purple)", "a_8ee8ae54bddfcb17d7d5c5f9bce41c0d"],
    ["1324454240911097908", "Crystal Ball (Blue)", "a_60f484900b4b331d62b51799ba98d001"],
    ["1324454240936263823", "Wizard Hat (Purple)", "a_c25b962e5cabb9a656f02c50095d6496"],
    ["1324454240961429554", "Wizard Hat (Blue)", "a_1457f73ad0c0fb0e881f0cdaadd9f166"],
    ["1324454240982401234", "Magical Wand (Purple)", "a_d3a9c3a1c89ccb0e1ab8724a5c965f48"],
    ["1324454241007435869", "Magical Wand (Green)", "a_3cf1ad31f0c0c77a90319c13632d808e"],
    ["1324454241028538418", "Mooncaps (Pink)", "a_b13180be7866281f6fa588a49dd7feb0"],
    ["1324454241049509968", "Mooncaps (Blue)", "a_25f7407a6a0c5de43736a1f24c3b7979"],
    ["1324454241074544720", "Cottage Home", "a_210b82b98876083ce393ecd92eb07260"],
    ["1144003752978829455", "Flaming Sword", "a_0f5d6c4dd8ae74662ee9c40722a56cbd"],
    ["1144006094134456352", "Magical Potion", "a_1dbc603c181999b9815cb426dfec71a6"],
    ["1144048390594908212", "Wizard's Staff", "a_db9baf0ba7cf449d2b027c06309dbe8d"],
    ["1144048977138946230", "Glowing Runes", "a_d650e22f6c4bab4fc0969e9d35edbcb0"],
    ["1144049316009353338", "Defensive Shield", "a_29a0533cb3de61aa8179810188f3830d"],
    ["1144049603109470370", "Skull Medallion", "a_9d67a1cbf81fe7197c871e94f619b04b"],
    ["1144049924397334651", "Treasure and Key", "a_4c9f2ec29c05755456dbce45d8190ed4"],
    ["1314020996327542894", "Aurora", "a_386445551be850bb16b73a225d0d0602"],
    ["1314020996361093171", "Polar Bear Hat", "a_a7e6467b5332ab7a2b725aa225e6c752"],
    ["1174460780842856588", "String Lights (Original)", "a_88f42fb7360d8224a670a50c3496f315"],
    ["1314020996432400404", "String Lights (Aurora)", "a_47136c333dc989a0f0f9852e878d3844"],
    ["1314020996461760542", "String Lights (Ember)", "a_63d17f42ee46a843d99a58655910bc6a"],
    ["1314020996491116575", "String Lights (Dusk)", "a_28e531da18a80b8287837332154c5f58"],
    ["1314020996516286485", "String Lights (Mix)", "a_dff769a0f922bb56ab0d4ba2bcbacfae"],
    ["1174459546748600481", "Snowglobe (Original)", "a_2ca5fb1ecf0dac410b38d76cb4aae7f9"],
    ["1314020996570812506", "Snowglobe (Wood)", "a_14088d7f62a47bf87196b56848751709"],
    ["1314020996600172554", "Snowglobe (Pink)", "a_62d47313767748fd144bf4088d559006"],
    ["1314020996629532686", "Snowglobe (Blue)", "a_b8fc6acd71909d7bed54090bde4ad2b1"],
    ["1314020996663087154", "Snowglobe (Green)", "a_3303df00e97bdda9d3f38045f6b407bd"],
    ["1174459480348565554", "Fresh Pine (Original)", "a_a0fafb7c7ee7f1e5b1442f44f3aa14b7"],
    ["1314020996692447234", "Fresh Pine (Cinnamon)", "a_242be8213824988ad65abc94df4032fa"],
    ["1314020996721803306", "Fresh Pine (Ribbon)", "a_4dc921596e511e93d7a9be971ae9d18d"],
    ["1309668861620260874", "Lofi Girl Outfit", "a_60cb281fac6d8f558efaf6dd9fe4dbe4"],
    ["1309668861645426729", "Playful Lofi Cat", "a_96f65d0aacc4a94b50ef7fb656d5826d"],
    ["1309668861674786877", "Sleepy ChilledCow", "a_6649e251a23f24935471ee02c212675b"],
    ["1309668861704146984", "Study Session", "a_28fbe43ba1ee217576dee69712bbb628"],
    ["1309668861729312898", "Group Hug", "a_8ad98d25ee4e4512704f759476eeb294"],
    ["1309668861788033074", "Cozy Post-It (Original)", "a_e671277ab6d18c0de00871347eed94a7"],
    ["1309668861758672997", "Cozy Post-It (Festive)", "a_eeedc607577a90be18c61e27dbe0008e"],
    ["1306330662940311726", "Cat Ear Headset", "a_fa39ba4d9eff38d2eeb47ebcb623e4ca"],
    ["1306330662965477478", "Bubble Tea", "a_5b1319abfc9f928479b68a73635f591d"],
    ["1306330662990643252", "Bunny Zzzs", "a_f081c6b2c85c5ebe5df42f1c24d45bb5"],
    ["1306330663015809024", "Sproutling", "a_3012fad396abbf24e325431800b51510"],
    ["1306330663036780695", "Bloomling", "a_306a56249fe3c3d2bc7a30041cb63e0e"],
    ["1306330663070334996", "Neon Nibbles", "a_126219d37fa9422dab6a075064453750"], ["1306330663091306608", "UwU XP", "a_e257ca83b5b164968fd036f69dbb2ad9"],
    ["1306330663116472371", "Hex Lights", "a_09bb4197c743ea31b7eb052eddd3e892"],
    ["1306752744258011166", "The Anomaly", "a_af5ee420e5f860ff2cdbb5fa4633f2cf"],
    ["1306752744278982737", "The Mark", "a_27f77b8147892bc271658ba19e4ecc06"],
    ["1303490165074825296", "The Monster You Created", "a_9bc421cef4bdcfffeb2344b44ad91b44"],
    ["1303490165099991143", "The Atlas Gauntlets", "a_cc1aab519baf2ab8cfa0151bed5263df"],
    ["1303490165120962651", "Flame Chompers", "a_8396e9830e3e288cd3aaa6daf18b605a"],
    ["1303490165150322698", "FISHBONES!", "a_84a67b33ef5b75e17f858a95648c973f"],
    ["1303490165171294268", "The Hexcore", "a_dbb1abd90367c1a31a94f7e162f3a3c3"],
    ["1303490165192265799", "Powered by Shimmer", "a_609fb5c17a4d5ff2e2bec1a1931a9caa"],
    ["1298033986571866112", "Kitsune", "a_be111e4303d634c55500202a61656e0b"], ["1298033986592837754", "Unicorn", "a_47c0f4b4a837894998d5a316acf74f87"],
    ["1298033986622328842", "Phoenix", "a_0e839cd79500e7b68e2bbbed54790c28"],
    ["1298033986643169360", "Dancing Fairies", "a_535aa3354b1a7395c271bb2f53be4275"],
    ["1298033986668335135", "Crystal Elk", "a_98c7600d304b86ca3b18272e1da05559"],
    ["1298033986693500960", "Mermaid Serenade", "a_efe3081ee3359a77b515575b5f7bc8c0"],
    ["1287835633485877369", "Spooky Cat Ears (Original)", "a_33656b7ed12cde00c1826b654cf65590"],
    ["1287835633515102228", "Spooky Cat Ears (Midnight)", "a_c4395b178205217ad09cae605ef11b1a"],
    ["1287835633536209079", "Candlelight (Original)", "a_3f29e6edfe1cff43736f644cf1d01278"],
    ["1287835633561239683", "Crimson Candlelight", "a_215876f6df5d2ca8502c54512d341c41"],
    ["1287835633590734848", "Dark Candlelight", "a_2c992af67565b20350b7e2934415929d"],
    ["1287835633615765524", "Dark Hood (Original)", "a_41445f736db3525135b6b9e1122f2254"],
    ["1287835633645125653", "Crimson Hood", "a_a78819f4d41900aa7698a1bafaf6af41"],
    ["1287835633674620949", "Plum Witch Hat", "a_5e8abacc7a7454d6b08b5cc84cac1d80"],
    ["1287835633703845888", "Midnight Witch Hat", "a_a8c5af1848e53cc221d149442c03828f"],
    ["1287835633733341224", "Zombie Food (Original)", "a_4f2b75e5adff09709702613ea0e2cb70"],
    ["1287835633762701382", "Zombie Food (Purple)", "a_604d1f0f336d41089acc3f82f458a99e"],
    ["1287835633787732070", "Bloodthirsty (Original)", "a_5cc3476f582a5649e64ab0a95504c4e9"],
    ["1287835633817227297", "Bloodthirsty (Green)", "a_eb790a48942b9159224655aca8f4cd51"],
    ["1287835633842258022", "Bloodthirsty (Gold)", "a_306d1140ca183b25e3970ee266a8dcfa"],
    ["1285465421029576704", "Ryu", "a_68cb6c21d6222cd9285c08068f39873d"], ["1285465421050548345", "Chun-Li", "a_bba133b88b21e1b4a36637335536c3a8"],
    ["1285465421071519825", "Ken", "a_f524554b7f42a214d15c226c344a5357"], ["1285465421096685639", "Akuma", "a_1e8cb6070b13f775a41384c84c5a53e1"],
    ["1285465421121851445", "Cammy", "a_c899a523b33e54210c0d5577a35907b4"], ["1285465421167988758", "Guile", "a_993ac691660d3d67b500d995e121b220"],
    ["1285465421193154560", "Juri", "a_dcfe10bac4a782ffb5eefef7a8003115"], ["1285465421214126100", "M. Bison", "a_66f69effef43b4f7c4f5d0739079a947"],
    ["1282816431850782730", "Twilight Chrysanthemums", "a_eb003dc2b5c6d85c8e18cc9336fcdad3"],
    ["1286504131325853739", "Morning Chrysanthemums", "a_a02f615e00ef516c98adf7e93ebe881f"],
    ["1282816431871754281", "Dusk and Dawn", "a_a44e9335ea869639fdf812f3642a56a6"],
    ["1282816431901118474", "Floral Harmony (Sunburst)", "a_b63917c64ad44020d2d5877a4f91907f"],
    ["1286504131392962641", "Floral Harmony (Sunburst) (Azure)", "a_00c55c9ce142069c7675d25f4b34e487"],
    ["1282816431922085888", "Autumn's Arbor (Original)", "a_fead934c894e95e070d8a0301f9f0b27"],
    ["1286504131439366184", "Autumn's Arbor (Aurora)", "a_a34bfbc057df1d328d4bf687d6109af8"],
    ["1282816431943057460", "Autumn Crown", "a_c509c4760e5e1a50fa341d68f3c1901b"],
    ["1282816431964028958", "Faces of the Moon", "a_50cfb73a4c52235363491855d3c3c3bc"],
    ["1157407831348228141", "Fox Hat (Original)", "a_7d305bca6cf371df98c059f9d2ef05e4"],
    ["1282820582282629171", "Chestnut Fox Hat", "a_141da6fb7f481b0cdf9dd88fc29514fa"],
    ["1282820582303334482", "Snow Fox Hat", "a_f8df108e52465c7c7c5e1841fabdda84"],
    ["1157409074422481023", "Fall Leaves (Original)", "a_5087f7f988bd1b2819cac3e33d0150f5"],
    ["1282820582345408595", "Scarlet Leaves", "a_bc63175fe462d8748b68ea5179249418"],
    ["1282820582366511229", "Woodland Leaves", "a_720a2045510ec16f9878237d2ff9873f"],
    ["1271174154514595891", "Kabuto", "a_084353360ae4f9b5b3b5f186e5525de0"], ["1271174241860980907", "Oni Mask", "a_a21393f8a2cb8eafbdfb5364fb1cbbae"],
    ["1271174324375519273", "Straw Hat", "a_3d1e6078b2e4c8865e0ad0f429d651b1"],
    ["1271174640026255380", "Sakura Ink", "a_13913a00bd9990ab4102a3bf069f0f3f"],
    ["1271174732577767626", "Sakura Warrior", "a_7cf09c7e78d6eb35ae354acc1d5cc676"],
    ["1271174810227179562", "Shuriken's Mark", "a_c32ce5680d4be96e059790ad493aa0fe"],
    ["1266160780928352268", "Yoru Dimensional Drift", "a_da532f804b47f1681006c2996eb07b2a"],
    ["1266160780978556969", "Viper Poison Cloud", "a_62cd9d7c0031a7c1eb5ad5cc96992189"],
    ["1220513989729976411", "Reyna's Leer", "a_a87e3efa4de2956331831681231ce63b"],
    ["1220513977683935373", "A Hint of Clove", "a_98555e40cc6802bd3a4fed906af1d992"],
    ["1220513984273186816", "Omen's Cowl", "a_c45abe8c7585fdb41b8d8d4d666f1588"],
    ["1266161342801383434", "Cypher Neural Theft", "a_b1efe77f379c6c9c6e47e6b6299d5a7d"],
    ["1220513995308400680", "FRAG OUT", "a_09de63526a45be1ddac70e84718ee04a"],
    ["1220514048068812901", "Blade Storm", "a_904b1989077c91fca1168d39bfcaa0a4"],
    ["1256321669426053192", "Midnight Sorceress", "a_4430a4ee89b7fba456e765db21f38485"],
    ["1256321669426053195", "Malefic Crown", "a_d1ea7b8650bf3d64a03304c2ceb7d089"],
    ["1256321669426053198", "Death's Edge", "a_fe63036018fefb8abe3172383497e3bf"],
    ["1256321669467865088", "Spirit Embers", "a_1005898c6acf56a9ac5010baf444f6fd"],
    ["1256321669467865091", "Eldritch Ring", "a_ef6fe8b27123eacccebe51c92a61587c"],
    ["1256321669467865094", "Arcane Sigil", "a_ef8d97374ffdbf140df1164be6c69e46"],
    ["1232071157746765906", "Black Hole", "a_6d16b27d9415cafe3b289053644337c4"],
    ["1232071712695386162", "Constellations", "a_8552f9857793aed0cf816f370e2df3be"],
    ["1232070870093008937", "Stardust", "a_a47890109a231f72dae7b17b27164676"],
    ["1232072121950146560", "Solar Orbit", "a_9a6bf0ab30a6719d6eb09fa4996984ca"],
    ["1232072859485208687", "Astronaut Helmet", "a_c9b84ee80a335a9d59b69352e34574f6"],
    ["1232072520249643028", "UFO", "a_6fdbddb6229453eac3bbb212edf5cd1c"], ["1228246010116050965", "Chromawave", "a_49c479e15533fb4c02eb320c9c137433"],
    ["1228251144065777765", "Cozy Cat", "a_77b7b6a740a9451e1ef39c0252154ef8"], ["1228251351415263242", "Oasis", "a_f740031cc97d1b7eb73c0d0ac1dd09f3"],
    ["1228251846032756796", "Rainy Mood", "a_e8c11f139e55dac538cdaafb3caa2317"],
    ["1228252042791878707", "Cozy Headphones", "a_bb71042ccd2ca277a69f086a4f3354d0"],
    ["1228252219502100530", "Doodling", "a_5873ecaa76fb549654b40095293f902e"], ["1197344326133502032", "Glitch", "a_e90ebc0114e7bdc30353c8b11953ea41"],
    ["1197344396983664670", "Cybernetic", "a_c6b3bc1dc49e5b284dca0b6437831004"],
    ["1197344575832981605", "Digital Sunrise", "a_cc83efd93ecd6e41857449c3c0ef9b22"],
    ["1197344636558114986", "Implant", "a_172fa9da0af8698e37f5e5de76637439"], ["1207047014769234001", "Fire", "a_a065206df7b011a5510e4e5bca7d49be"],
    ["1207047597294886923", "Water", "a_250640ab00a8837a1d56f35879138177"], ["1207047808838799410", "Air", "a_554b7c34f7b6c709f19535aacb128e7b"],
    ["1207048049571139584", "Earth", "a_fa014594d4b2b4249e1098c0adc85b47"], ["1207048289610899526", "Lightning", "a_365eed4178528fe8293c4212e8e2d5cb"],
    ["1207048656289534022", "Balance", "a_82e4df4028396ad5ccaaafb397fa6248"],
    ["1237653964582031400", "Pirate Captain", "a_798a5bcbb11067e4d9ab339e51d2a16c"],
    ["1237654031732703272", "Scallywag", "a_78f326d95c0193c317470e3e81db81e7"],
    ["1237654124443734026", "Good Ol' Pepper", "a_9cc1c1426ea5478aac7be6cdefdbc568"],
    ["1237654224712765440", "Crossbones", "a_7f863078aee4932cd50ee4e3b55d3035"],
    ["1237654615474962472", "Cannon Fire", "a_91a33236cf2728310a3a29bbdc8e0d29"],
    ["1237654692985700352", "Helmsman", "a_b98093bb7723235a4cd2792762795640"], ["1245087661316898877", "Joystick", "a_795573a62c6d9b583f3029100f90d56b"],
    ["1245087724265013299", "Clyde Invaders", "a_e72e44eeea89e92dc02c9bec8b02d158"],
    ["1245087850177888356", "Pipedream", "a_8c17e799bfeffa797042569a1ebcafc0"], ["1245087912350187520", "Hot Shot", "a_fa253f928314c8eee54e913f90039eab"],
    ["1245087968759382207", "Mallow Jump", "a_492f6b54b761c0a14d9dbc9c98aaa0f5"],
    ["1245088023452975104", "Slither 'n Snack", "a_49ffdb1883d8c644a8eb68711ee58be9"],
    ["1217624148080332820", "Honeyblossom", "a_27bbf0b53b1054cf61e9a4c0e8d4027f"],
    ["1217625289681801316", "Dandelion Duo", "a_629689577fa1da2ef0061a5a8c930de1"],
    ["1217625572168044604", "Hugh the Rainbow", "a_0c0eeb351ae2cf48c6e1eee2cae49d40"],
    ["1217625794382401577", "Strawberry Vine", "a_9867b1ba56601e745cfe741e6b00b835"],
    ["1217626024540508170", "Butterflies", "a_4cd9ae5a8d103c219eacd3674d7730cd"],
    ["1217626219651006495", "The Petal Pack", "a_ab95c78401ce4ec85c25a6d308db9d85"],
    ["1237649939027333232", "Feelin' Awe", "a_89155faed81b205d59fbbefa4316952d"],
    ["1237650023794081823", "Feelin' Panic", "a_f11c214394044d001d81c983dcab354f"],
    ["1237650103980920872", "Feelin' Nervous", "a_2d792aad5003faf6809e26879a7eae6b"],
    ["1237650179721527347", "Feelin' Scrumptious", "a_9d35467f282b8c72a26f5aa40aa2a637"],
    ["1144058522808614923", "DISXCORE Headset", "a_d3da36040163ee0f9176dfe7ced45cdc"],
    ["1144058844004233369", "Futuristic UI", "a_fed43ab12698df65902ba06727e20c0e"], ["1144059132517826601", "Smoke", "a_10b9f886b513b77ccdd67c8784f1a496"],
    ["1483857762890022923", "Snowy", ""], ["1479561706672885811", "Ice", ""], ["1485784028710830242", "New Year", ""]
];

// Profile effects: [shop id, name]
const EFFECTS = [
    ["1574557822639804446", "Snowed In"], ["1574559751944282263", "Nevermore Noel"], ["1572014774433353779", "Bad Hare Day"],
    ["1572015223584329910", "Shattered Wings Noir"], ["1572015402534576208", "Vengeance Noir"], ["1572015543051886652", "Starfall Tides Noir"],
    ["1572015702087311570", "Spirit of the Kitsune Noir"], ["1476290495117525062", "Hoshimi Miyabi"], ["1476290961180069988", "Ellen Joe"],
    ["1476291398549635112", "Billy Kid"], ["1564419597501989044", "Deadpool"], ["1564420850902507540", "Wolverine"], ["1556803454863937566", "Hook"],
    ["1556808801229873322", "Dark Moon Crows (Base)"], ["1556809105601990721", "Dark Moon Crows (Blood Moon)"], ["1556809408984391730", "Bloodweb"],
    ["1561805807509569566", "Papel Picado"], ["1559633476419059792", "Halloween Forever"], ["1559647861375766689", "Pumpkin King"],
    ["1545536891753857144", "Autumn Garden"], ["1545538298884259930", "Odette"], ["1544102836437123182", "Mer-Bubbles"],
    ["1544103361148755998", "Mermaid Muse"], ["1544103047083466772", "Dancing Dolphins"], ["1541462269999972432", "Mothman"],
    ["1541460613727911936", "Moonflowers (Base)"], ["1541461252587397270", "Moonflowers (Jackalope)"], ["1541458389949874236", "Jersey Devil"],
    ["1541462491387662336", "La Llorona"], ["1538992070226608158", "Whispering Rose"], ["1538992284379652136", "Midnight Howl"],
    ["1538992498695872543", "Shattered Wings"], ["1536487740575846491", "Death's-Head Hawkmoth"], ["1536488170999521290", "Praying Mantis"],
    ["1536488550441291816", "Dragonfly"], ["1533920512722604172", "Lord of the Dead (Blue)"], ["1533921032404992123", "Lord of the Dead (Red)"],
    ["1533921239918182611", "Hades' Throne (Blue)"], ["1533921674792013864", "Hades' Throne (Red)"], ["1533921966996586707", "Hellhound"],
    ["1533925148925628628", "Those Left Behind"], ["1531412408390914118", "Solar Rays"], ["1531412671637880892", "Suncatchers"],
    ["1531413035569254500", "Golden Ripples"], ["1519795377681731806", "Shiver"], ["1252405017688936508", "Saya"], ["1252405239693447208", "Wake Up!"],
    ["1252405251949203497", "Tocotoco"], ["1516561413848694894", "Always Watching"], ["1516560602187825362", "Let's Play"],
    ["1516560866609467452", "Trapped Souls"], ["1466972314351436048", "Cycling Lights (RGB)"], ["1466972315265798215", "Cycling Lights (Vaporwave)"],
    ["1466971321668730923", "Cycling Lights (Iridescent)"], ["1466974184935526606", "Ambient Ripples (Arctic)"],
    ["1466974184935526609", "Ambient Ripples (Lavender)"], ["1466974184935526607", "Ambient Ripples (Bubblegum)"],
    ["1466974184935526608", "Ambient Ripples (Golden)"], ["1513676556483166358", "Falling With Style (Base)"],
    ["1513679189214101584", "Falling With Style (Clouds Only)"], ["1513672813473435668", "Peek a Boo"], ["1508886220908925130", "First Breath"],
    ["1508888749524648027", "Falling Stars"], ["1508885191136120943", "Midnight Mantas"], ["1506052523436281986", "Spray Doodles (Artist)"],
    ["1506051886019510322", "Spray Doodles (No Artist)"], ["1503450343152029737", "Soaring Mando"], ["1503450640985362544", "Hover Pram"],
    ["1503450959014137976", "Mando and Grogu"], ["1500910942739894372", "Starlight Wand"], ["1500910723621060658", "Cosmic Guardian"],
    ["1500910389003816990", "Heart Beam"], ["1498448124497236140", "Cherry Surprise"], ["1498448616115671222", "Bananabelle"],
    ["1498448402340515870", "Berry Cute"], ["1495807466854682624", "Cloud Nine"], ["1495807809747423302", "Star Struck"],
    ["1493446745059754035", "Ladybug Luau"], ["1493448979101519982", "Buggy Branches"], ["1488246427707768867", "Hello Kitty"],
    ["1488246953904181439", "Pompompurin"], ["1488247284926910504", "Cinnamoroll"], ["1488247516058353757", "Kuromi x My Melody"],
    ["1488247837090381975", "LittleTwinStars"], ["1488248082951835748", "Playground Pals"], ["1481391006199971951", "Spider-Man"],
    ["1481391634234085559", "Venom"], ["1479189863629852682", "Enchanted Cosmos"], ["1479187981083349214", "Cloud Kingdom"],
    ["1479190288936210433", "Dream Hop Portal"], ["1478148847208239184", "Lucky Era"], ["1466978489608441993", "Neon Glow (Kunzite)"],
    ["1466978489608441991", "Neon Glow (Aquamarine)"], ["1466978489608441990", "Neon Glow (Amethyst)"], ["1466978489608441994", "Neon Glow (Peridot)"],
    ["1466978489608441995", "Neon Glow (Ruby)"], ["1466978489608441992", "Neon Glow (Emerald)"], ["1466978489608441996", "Neon Glow (Sapphire)"],
    ["1466975928587653174", "Drifting Glow (Twilight)"], ["1466975928587653173", "Drifting Glow (Sunset)"],
    ["1466975928587653172", "Drifting Glow (Radioactive)"], ["1466977017915379894", "Electric Aura (Thistle)"],
    ["1466977017915379893", "Electric Aura (Quartz)"], ["1466977017915379892", "Electric Aura (Icy)"], ["1459194821553033257", "Match Made"],
    ["1459194821582520352", "Flying Solo"], ["1459194821641240659", "Hunny Bunnies"], ["1459194821666406495", "Lone Wolf"],
    ["1459194821691572438", "Cutesy"], ["1459194821720932384", "Lil Stinker"], ["1465521544049721537", "Crimson Stallion"],
    ["1465521972363661449", "Sky Lanterns"], ["1462116614186074373", "Gothic Arches"], ["1462116613707796562", "Dark Roses (Nightshade)"],
    ["1462116613712253044", "Dark Roses (Black)"], ["1462116613724569641", "Dark Roses (White)"], ["1462116613728895057", "Dark Roses (Blue)"],
    ["1462116613745676445", "Nevermore (Midnight)"], ["1462116613758128149", "Nevermore (Crimson)"], ["1462116613775167569", "Nevermore (White)"],
    ["1461062060325601280", "The Hermit"], ["1461062060346572953", "The Tower"], ["1461062060371738694", "The Magician"],
    ["1458479739110166559", "Dream Waves (Blue)"], ["1458479739110166560", "Dream Waves (Pink)"], ["1458479739110166561", "Dream Waves (Purple)"],
    ["1458479739110166562", "Dream Waves (Green)"], ["1458479739110166563", "Dream Waves (White)"], ["1458472704721158372", "Counting Sheep"],
    ["1458472704758907155", "Star Drift"], ["1447654090690531430", "Aries"], ["1447654090766159902", "Taurus"], ["1447654090837463160", "Gemini"],
    ["1447654090950709350", "Cancer"], ["1447654091047178423", "Leo"], ["1447654091122675854", "Virgo"], ["1447654091193978940", "Libra"],
    ["1447654091261087945", "Scorpio"], ["1447654091336585306", "Sagittarius"], ["1447654091416277104", "Capricorn"], ["1447654091521134833", "Aquarius"],
    ["1447654091600826398", "Pisces"], ["1447609133061640345", "Woodsprites"], ["1447609133086806160", "Hallelujah Mountains"],
    ["1447609133111971963", "Nightwraith"], ["1432550259002966056", "Cosmic Storm"], ["1432550259023937686", "Planet Rings"],
    ["1432550258382209034", "Star Swirl (Blue)"], ["1432550258390470687", "Star Swirl (Amethyst)"], ["1432550258394534070", "Star Swirl (Rose)"],
    ["1432550258403180644", "Star Swirl (Dusk)"], ["1432550258449317959", "Cosmic Twilight (Fuschia) (Fuchsia)"],
    ["1432550258424152235", "Cosmic Twilight (Dusk)"], ["1432550258432544818", "Cosmic Twilight (Beryl)"],
    ["1432550258440671332", "Cosmic Twilight (Amethyst)"], ["1437881614242938900", "Encom Grid"], ["1437881614263910585", "The Grid Fireworks"],
    ["1437881614289076366", "Light Cycles"], ["1428438924937793627", "Black Flash"], ["1428438924962959421", "Unlimited Void"],
    ["1428438924988125224", "Malevolent Shrine"], ["1420045363225559160", "WEEEEE~"], ["1420045363254919208", "Maple Mornings"],
    ["1420045363288473610", "Cozy Flower"], ["1420225379314044958", "Every Profile is a Stage (Orange)"],
    ["1420225379318370344", "Every Profile is a Stage (Teal)"], ["1412514944875888730", "Loot Shower"], ["1412514944896860213", "Doin' the robot"],
    ["1412514944917831720", "The Timekeeper"], ["1409898407996166176", "Starfall Rings"], ["1409898408021458976", "Liquid Moonlight"],
    ["1409898408042303629", "Moonlit Crystals"], ["1404558257225207839", "Spring Rain"], ["1404558257250373692", "Butterfly Haven"],
    ["1404558257275539466", "Wind Chime"], ["1402472280663261286", "hehe so random xP"], ["1402472280688168990", "Rawr xD Splash"],
    ["1402472280352755764", "Kawaii Clouds (Original)"], ["1402472280705204246", "Kawaii Clouds (Blue)"], ["1351351503339913256", "Magic Mists"],
    ["1427463138634109028", "Infinite Swirl"], ["1395905165894095000", "Galactus"], ["1395905165919260805", "The Fantastic Four"],
    ["1395905165944426577", "Silver Surfer"], ["1394404301417349230", "Yunara's Aion Er'na"], ["1394404301446578280", "Spirit Blossom Springs"],
    ["1394404301467680879", "Ahri's Floating Ducks"], ["1387888352807747684", "Join the Alliance"], ["1387888352832913499", "Duchess Astro"],
    ["1387888352782581871", "Critical Damage"], ["1387888352757416128", "Titan vs Astro"], ["1387888352853885098", "Skibidi Toilets"],
    ["1385050947956248696", "the same duck"], ["1385050947914305697", "Lots of bubbles"], ["1385050947939602482", "Firefly Meadow"],
    ["1293373563381878836", "D20 Roll"], ["1293373563407175680", "Red Dragon"], ["1293373563432341574", "Beholder"], ["1293373563457507463", "Mimic"],
    ["1366494385671245826", "Bonsai Eternity"], ["1366494385692217495", "Shadow Strike"], ["1366494385717383198", "Zen Garden"],
    ["1379220459094020219", "Angelic Intervention"], ["1379220459114991798", "Fae Trickery"], ["1379220459135963257", "Zombie Apocalypse"],
    ["1379220459161128960", "Dragon's Approach"], ["1379220459182096414", "Primal Hunger"], ["1373015260528902205", "Full Cowling"],
    ["1373015260549873715", "Cluster"], ["1373015260570845185", "League of Villains"], ["1369434230895018004", "Farming Town"],
    ["1369434230916120616", "Fishing Village"], ["1369434230936961095", "Baking Challenge"], ["1365410895928234155", "Lightsaber Mastery (Blue)"],
    ["1365410896154853386", "Lightsaber Mastery (Green)"], ["1365410896175697930", "Entering Hyperspace"], ["1365410896196669480", "Darth Vader Arrives"],
    ["1357589632644022373", "Keyboard Cats"], ["1357589632434569226", "F in Chat (Black)"], ["1357589632438636654", "F in Chat (White)"],
    ["1357589632694616175", "Sweet Copium"], ["1354894010761744455", "Lazy Loaf"], ["1354894010790969454", "Capyccino"],
    ["1354894010811941054", "Pancake Pals"], ["1352407446416658493", "Nature is Healing"], ["1352407446441951242", "Nom Kitty Crunch"],
    ["1352407446466990130", "Tumbleweeds"], ["1343751621204512829", "Deep Dive"], ["1343751617421381773", "Starfall Tides (Original)"],
    ["1343751617429766165", "Starfall Tides (Rose)"], ["1343751617438023680", "Starfall Tides (Void)"],
    ["1343751617446543372", "Starfall Tides (Nightshade)"], ["1343751620814573569", "Lava Lamp (Original)"], ["1343751620886007848", "Lava Lamp (Pink)"],
    ["1343751620894130318", "Lava Lamp (Blue)"], ["1343751620906848297", "Lava Lamp (Slime)"], ["1139323100568244355", "Magic Hearts (Original)"],
    ["1341895113089220722", "Magic Hearts (Blue)"], ["1341895142495359141", "Magic Hearts (Gold)"], ["1341506444272336896", "Wishful Beginnings"],
    ["1341506444293308416", "Magical Girl Energy"], ["1139323101881061466", "Power Surge (Original)"], ["1341506443920015360", "Power Surge (Green)"],
    ["1341506443928403968", "Power Surge (Fuchsia)"], ["1139323093551165533", "Shatter (Original)"], ["1341506443940986880", "Shatter (Purple)"],
    ["1341506443945181184", "Shatter (Blue)"], ["1341506444310085632", "Close Combat"], ["1139323101008642101", "Shuriken Strike (Original)"],
    ["1341506443957764096", "Shuriken Strike (Yellow)"], ["1341506443961958400", "Shuriken Strike (Blue)"], ["1212582298893946880", "Dreamy (Original)"],
    ["1341506443974541312", "Dreamy (Pink)"], ["1341506443978735616", "Dreamy (Green)"], ["1341506443987124224", "Dreamy (Blue)"],
    ["1341506443991318528", "Dreamy (Yellow)"], ["1212582372877541427", "Ki Detonate (Original)"], ["1341506444003901440", "Ki Detonate (Blue)"],
    ["1341506444008095744", "Ki Detonate (Yellow)"], ["1341506444016484352", "Ki Detonate (Green)"], ["1341506444020678656", "Ki Detonate (Red)"],
    ["1212582452640350238", "Sushi Mania (Original)"], ["1341506444033261568", "Sushi Mania (Green)"], ["1341506444041650176", "Sushi Mania (Blue)"],
    ["1341506444045844480", "Sushi Mania (Pink)"], ["1341506444054233088", "Sushi Mania (Yellow)"], ["1333866045412474911", "Bearly Afloat"],
    ["1333866045433446410", "Roses Galore (Red)"], ["1333866045450223740", "Roses Galore (Blue)"], ["1333866045470933105", "Heartstring Theory (Red)"],
    ["1333866045492166756", "Heartstring Theory (Blue)"], ["1333278032915464263", "Fog of War"], ["1333278032940630046", "Wonder Construction"],
    ["1333278032965795972", "Science Victory"], ["1202061726212947968", "Dragon Dance"], ["1329611507381829702", "Twist of Luck"],
    ["1329611507402801312", "Koi Garden"], ["1202059628112777256", "Fortune Flurry"], ["1202061510529257522", "Midnight Celebration"],
    ["1326333074174382111", "Clockwork Butterflies"], ["1326333074191159439", "Cloud Zeppelin"], ["1326333074212130859", "Innovator's Masterwork"],
    ["1324454241095647351", "Enchanted Forest"], ["1324454241120813056", "Portal Beyond (Purple)"], ["1324454241141784697", "Portal Beyond (Blue)"],
    ["1324454241196310685", "Mooncap Forest (Pink)"], ["1324454241221476525", "Mooncap Forest (Blue)"], ["1139323092645183591", "Hydro Blast"],
    ["1139323093991575696", "Sakura Dreams"], ["1139323099251232828", "Mystic Vines"], ["1139323099687436419", "Pixie Dust"],
    ["1314020996776329279", "Aurora Dreams"], ["1314020996864413717", "Penguins on Ice"], ["1146328960951668776", "Deck the halls (Original)"],
    ["1314020996927328276", "Deck the Halls (Aurora)"], ["1314020996960882789", "Deck the Halls (Dusk)"],
    ["1314020996990242816", "Deck the Halls (Ember)"], ["1314020997019602984", "Deck the Halls (Mix)"],
    ["1146328961417224193", "Snowy Shenanigans (Original)"], ["1314020997078323200", "Snowy Shenanigans (Giddy)"],
    ["1314020997107683411", "Snowy Shenanigans (Jolly)"], ["1314020997137043578", "Snowy Shenanigans (Smooch)"],
    ["1314020997166403624", "Snowy Shenanigans (Suave)"], ["1309668861817393263", "Lofi Girl Snow Angel"],
    ["1309668861846753372", "Lofi Girl Study Break"], ["1309668861901279422", "Lofi Cat Zoomies (Original)"],
    ["1309668861871919316", "Lofi Cat Zoomies (Festive)"], ["1306330663137443991", "Plushie Party"], ["1306330663162609685", "Bubble Tea Bliss"],
    ["1306330663183581247", "Kawaii Mode"], ["1306752744299954306", "Arcane Epiphany"], ["1303490165213237338", "Jinx and Pow-Pow"],
    ["1303490165234208810", "Ekko's Aeroglider Stunts"], ["1303490165255180298", "Paint the Town Blue"], ["1298033986727055370", "Spirit of the Kitsune"],
    ["1298033986752221204", "Flutter and Frolic"], ["1298033986777387059", "Mermaid Whisperer"], ["1158572178179108968", "Ghoulish Graffiti (Original)"],
    ["1287835633867559022", "Blazing Ghoulish Graffiti"], ["1287835633896783952", "Neon Ghoulish Graffiti"],
    ["1158572275507937342", "Dark Omens (Original)"], ["1287835633947115570", "Infernal Dark Omens"], ["1287835633980669972", "Midnight Dark Omens"],
    ["1158572263411556373", "Zombie Slime (Original)"], ["1287835634005970994", "Bubblegum Zombie Slime (Crimson)"],
    ["1287835634035331072", "Midnight Zombie Slime"], ["1285465421239291904", "Street Fighter 6"], ["1285465421260263464", "Akuma's Wrath"],
    ["1285465421285429258", "M. Bison's Return"], ["1285465421306400858", "Classic Street Fighter"], ["1282816431985004594", "Twilight Grove"],
    ["1286504131518791816", "Sunrise Grove"], ["1282816432001777794", "Autumn Equinox"], ["1282816432026943488", "Sun and Moon"],
    ["1159280677246742548", "Fall Foliage (Original)"], ["1282820582408192061", "Scarlet Fall Foliage"], ["1282820582429298748", "Woodland Fall Foliage"],
    ["1159280847262859364", "Lilypad Life (Original)"], ["1285681070196396177", "Midnight Lilypad Life"], ["1285681070196396179", "Muddy Lilypad Life"],
    ["1271174907081789524", "Oni's Curse"], ["1271175049168031815", "Of Ink and Steel"], ["1271175120437641261", "Sakura Katana"],
    ["1266493591207940133", "Yoru Dimensional Rip"], ["1220432740638523543", "ACE"], ["1220432647453409384", "Clove's Ruse"],
    ["1220432697718083614", "The Immortal Clove"], ["1256321669467865097", "Arcane Summons"], ["1256321669493166214", "Vengeance"],
    ["1256321669493166217", "Spirit Flame"], ["1232073608168472638", "Twilight"], ["1232073286582538261", "Shooting Stars"],
    ["1232073448415821854", "Supernova"], ["1228233390260486164", "Study Spot"], ["1228234634379132958", "All Nighter"],
    ["1228237157554978817", "Watercolors"], ["1197344693630009424", "Nightrunner"], ["1197344764174008452", "Uplink Error"],
    ["1207049115339591681", "Rock Slide"], ["1207049364464345158", "Vortex"], ["1207049498065375343", "Mastery"], ["1237654783209508904", "Jolly Roger"],
    ["1237654867330469949", "Forgotten Treasure"], ["1237654942202990602", "Haunted Man O' War"], ["1245088094437507163", "Space Evader"],
    ["1245088205330710539", "Turbo Drive"], ["1245088254647205991", "Twinkle Trails"], ["1217626509737459852", "Petal Serenade"],
    ["1217627051217911848", "Fellowship of the Spring"], ["1217627230818009171", "Spring Bloom"], ["1237650411410685972", "Feelin' Mischievous"],
    ["1237650542772228096", "Feelin' 90s"], ["1237650618777075712", "Feelin' Pizzazz"], ["1139323098370424932", "Boost Relic"],
    ["1139323103193878569", "Cyberspace"], ["1409978969670815795", "Blast Off"]
];

// Nameplates: [shop id, name, picture folder, palette]. Ones whose folder the ecp1 format can't carry are left out
const NAMEPLATES = [
    ["1574557184585629726", "Yule Cat", "nameplates/yule_cat/1574557184585629726/", "white"],
    ["1574557542804095046", "Snow Day", "nameplates/snow_day/1574557542804095046/", "cobalt"],
    ["1572013769112948846", "Bunny Rawr", "nameplates/bunny_rawr/1572013769112948846/", "white"],
    ["1572013975967633548", "Love Bites", "nameplates/love_bites/1572013975967633548/", "white"],
    ["1572014083983671376", "Wandering Eyes", "nameplates/wandering_eyes/1572014083983671376/", "black"],
    ["1572014234622107708", "Cat Beans Noir", "nameplates/cat_beans_noir/1572014234622107708/", "white"],
    ["1572014352939094118", "Butterfly Waltz Noir", "nameplates/butterfly_waltz_noir/1572014352939094118/", "black"],
    ["1572014460439236760", "Star Struck Noir", "nameplates/star_struck_noir/1572014460439236760/", "black"],
    ["1572014540537725059", "Moon Bloom Noir", "nameplates/moon_bloom_noir/1572014540537725059/", "black"],
    ["1572014670087323768", "Spirit Wolf Noir", "nameplates/spirit_wolf_noir/1572014670087323768/", "black"],
    ["1476287033742721187", "Hoshimi Miyabi", "nameplates/hoshimi_miyabi/1476287033742721187/", "teal"],
    ["1476288619277979648", "Ellen Joe", "nameplates/ellen_joe/1476288619277979648/", "white"],
    ["1476288377253789889", "Billy Kid", "nameplates/billy_kid/1476288377253789889/", "crimson"],
    ["1476287889938714644", "Eous", "nameplates/eous/1476287889938714644/", "violet"],
    ["1476287390107832320", "One-Dennyboo", "nameplates/one-dennyboo/1476287390107832320/", "lemon"],
    ["1476287649194180758", "Overtimeboo", "nameplates/overtimeboo/1476287649194180758/", "cobalt"],
    ["1476288117223850160", "Biggest Fan", "nameplates/biggest_fan/1476288117223850160/", "bubble_gum"],
    ["1564418612779946105", "Deadpool", "nameplates/deadpool/1564418612779946105/", "crimson"],
    ["1564419092574765086", "Wolverine", "nameplates/wolverine/1564419092574765086/", "lemon"],
    ["1564419285638582383", "Deadpool/Wolverine", "nameplates/deadpool/wolverine/1564419285638582383/", "crimson"],
    ["1556807670403702794", "Scratch Marks (Red)", "nameplates/scratch_marks/1556807670403702794/", "crimson"],
    ["1556807932140851240", "Scratch Marks (Teal)", "nameplates/scratch_marks/1556807932140851240/", "sky"],
    ["1556808071609712640", "Scratch Marks (Purple)", "nameplates/scratch_marks/1556808071609712640/", "berry"],
    ["1556808246776434708", "Dark Moon (Base)", "nameplates/dark_moon/1556808246776434708/", "black"],
    ["1556808521750945913", "Dark Moon (Blood Moon)", "nameplates/dark_moon/1556808521750945913/", "crimson"],
    ["1556803113887989800", "Bloodweb", "nameplates/bloodweb/1556803113887989800/", "crimson"],
    ["1561803485622575244", "Calavera (Purple)", "nameplates/calavera/1561803485622575244/", "berry"],
    ["1561803720419967158", "Calavera (Red)", "nameplates/calavera/1561803720419967158/", "crimson"],
    ["1561804071151730749", "Calavera (Blue)", "nameplates/calavera/1561804071151730749/", "cobalt"],
    ["1559632434109091910", "Jack Skellington", "nameplates/jack_skellington/1559632434109091910/", "violet"],
    ["1559632988885618788", "Sally", "nameplates/sally/1559632988885618788/", "bubble_gum"],
    ["1559633219555557497", "Zero Lights the Night", "nameplates/zero_lights_the_night/1559633219555557497/", "cobalt"],
    ["1545193669932482620", "Alt Raccoon Fur", "nameplates/alt_raccoon_fur/1545193669932482620/", "black"],
    ["1545193190783586314", "Leopard Print", "nameplates/leopard_print/1545193190783586314/", "black"],
    ["1545193498725322762", "Lunar Wolf Fur", "nameplates/lunar_wolf_fur/1545193498725322762/", "sky"],
    ["1545193363958005790", "Tiger Print", "nameplates/tiger_print/1545193363958005790/", "black"],
    ["1545534249216638986", "Harvest Mouse (Brown)", "nameplates/harvest_mouse/1545534249216638986/", "berry"],
    ["1545534622782455918", "Harvest Mouse (Gray)", "nameplates/harvest_mouse/1545534622782455918/", "sky"],
    ["1545536600677814393", "Toadstools", "nameplates/toadstools/1545536600677814393/", "teal"],
    ["1544102433343668364", "Mer-Bubbles", "nameplates/mer-bubbles/1544102433343668364/", "sky"],
    ["1544102714131091496", "Pearly Waves", "nameplates/pearly_waves/1544102714131091496/", "cobalt"],
    ["1544102562620375061", "Rainbow Daydreams", "nameplates/rainbow_daydreams/1544102562620375061/", "violet"],
    ["1541458062701895761", "Ghost Moth", "nameplates/ghost_moth/1541458062701895761/", "black"],
    ["1541454524210745364", "Moonflowers (Base)", "nameplates/moonflowers/1541454524210745364/", "forest"],
    ["1541457836360601652", "Moonflowers (Jackalope)", "nameplates/moonflowers/1541457836360601652/", "forest"],
    ["1541454356434395136", "Jersey Devil", "nameplates/jersey_devil/1541454356434395136/", "white"],
    ["1538991537399136407", "Mystic Rose Petals", "nameplates/mystic_rose_petals/1538991537399136407/", "black"],
    ["1538991722535714867", "Spirit Wolf", "nameplates/spirit_wolf/1538991722535714867/", "white"],
    ["1538991887497695252", "Butterfly Waltz", "nameplates/butterfly_waltz/1538991887497695252/", "white"],
    ["1536487054613942324", "Jumping Spider", "nameplates/jumping_spider/1536487054613942324/", "crimson"],
    ["1536487277646323853", "Water Strider", "nameplates/water_strider/1536487277646323853/", "sky"],
    ["1536487394369609739", "Dung Beetle", "nameplates/dung_beetle/1536487394369609739/", "sky"],
    ["1536487566893649941", "Bug Colony", "nameplates/bug_colony/1536487566893649941/", "black"],
    ["1533919389806493928", "Eternal Damnation (Blue)", "nameplates/eternal_damnation/1533919389806493928/", "black"],
    ["1533919549156622436", "Eternal Damnation (Red)", "nameplates/eternal_damnation/1533919549156622436/", "black"],
    ["1533920310716268696", "Phantom Tides", "nameplates/phantom_tides/1533920310716268696/", "black"],
    ["1531411317477478654", "Spectrum Array", "nameplates/spectrum_array/1531411317477478654/", "bubble_gum"],
    ["1531411499086516244", "Suncatchers", "nameplates/suncatchers/1531411499086516244/", "crimson"],
    ["1527811929081511976", "All Summer", "nameplates/all_summer/1527811929081511976/", "berry"],
    ["1519795219208470720", "Shark Fin", "nameplates/shark_fin/1519795219208470720/", "sky"],
    ["1516560337070198894", "Always Watching", "nameplates/always_watching/1516560337070198894/", "black"],
    ["1516559776023187547", "Water Stalker", "nameplates/water_stalker/1516559776023187547/", "black"],
    ["1516560201149452398", "Trapped Souls", "nameplates/trapped_souls/1516560201149452398/", "black"],
    ["1514656286950555708", "Cycling Lights (RGB)", "nameplates/cycling_lights/1514656286950555708/", "crimson"],
    ["1514656842826125383", "Cycling Lights (Vaporwave)", "nameplates/cycling_lights/1514656842826125383/", "cobalt"],
    ["1514657001030942871", "Cycling Lights (Iridescent)", "nameplates/cycling_lights/1514657001030942871/", "violet"],
    ["1514654925525618839", "Ambient Ripples (Arctic)", "nameplates/ambient_ripples/1514654925525618839/", "cobalt"],
    ["1514655858230038659", "Ambient Ripples (Lavender)", "nameplates/ambient_ripples/1514655858230038659/", "violet"],
    ["1514655584689848391", "Ambient Ripples (Bubblegum)", "nameplates/ambient_ripples/1514655584689848391/", "bubble_gum"],
    ["1514655725094436974", "Ambient Ripples (Golden)", "nameplates/ambient_ripples/1514655725094436974/", "crimson"],
    ["1513664911819931859", "Buzz Lightyear", "nameplates/buzz_lightyear/1513664911819931859/", "violet"],
    ["1513665092548563095", "The Clawww", "nameplates/the_clawww/1513665092548563095/", "cobalt"],
    ["1510049012068122634", "Algeria", "nameplates/algeria/1510049012068122634/", "clover"],
    ["1511103829410840677", "Argentina", "nameplates/argentina/1511103829410840677/", "sky"],
    ["1511110580616826960", "Australia", "nameplates/australia/1511110580616826960/", "cobalt"],
    ["1511105808501444649", "Austria", "nameplates/austria/1511105808501444649/", "crimson"],
    ["1511107614748971160", "Belgium", "nameplates/belgium/1511107614748971160/", "black"],
    ["1511104038140121219", "Brazil", "nameplates/brazil/1511104038140121219/", "clover"],
    ["1510049837851349143", "Cabo Verde", "nameplates/cabo_verde/1510049837851349143/", "cobalt"],
    ["1511102212888334587", "Canada", "nameplates/canada/1511102212888334587/", "crimson"],
    ["1511104438629040238", "Colombia", "nameplates/colombia/1511104438629040238/", "cobalt"],
    ["1511106112345084075", "Croatia", "nameplates/croatia/1511106112345084075/", "crimson"],
    ["1511102910937956545", "Curacao", "nameplates/curacao/1511102910937956545/", "cobalt"],
    ["1511106472854028399", "Czechia", "nameplates/czechia/1511106472854028399/", "sky"],
    ["1510050686048665691", "DR Congo", "nameplates/dr_congo/1510050686048665691/", "sky"],
    ["1511104859305148517", "Ecuador", "nameplates/ecuador/1511104859305148517/", "lemon"],
    ["1510049159988777020", "Egypt", "nameplates/egypt/1510049159988777020/", "black"],
    ["1511107752762544188", "England", "nameplates/england/1511107752762544188/", "white"],
    ["1511108080325103780", "France", "nameplates/france/1511108080325103780/", "cobalt"],
    ["1511108725333823568", "Germany", "nameplates/germany/1511108725333823568/", "black"],
    ["1510051062466478221", "Ghana", "nameplates/ghana/1510051062466478221/", "clover"],
    ["1511103041712034093", "Haiti", "nameplates/haiti/1511103041712034093/", "cobalt"],
    ["1511111194394628196", "Iran", "nameplates/iran/1511111194394628196/", "teal"],
    ["1511111889554243736", "Iraq", "nameplates/iraq/1511111889554243736/", "black"],
    ["1511110694861406390", "Japan", "nameplates/japan/1511110694861406390/", "white"],
    ["1511114745862819850", "Jordan", "nameplates/jordan/1511114745862819850/", "forest"],
    ["1511102617143607467", "Mexico", "nameplates/mexico/1511102617143607467/", "clover"],
    ["1510049352746274966", "Morocco", "nameplates/morocco/1510049352746274966/", "crimson"],
    ["1511109201571741809", "Netherlands", "nameplates/netherlands/1511109201571741809/", "cobalt"],
    ["1511111041520504832", "New Zealand", "nameplates/new_zealand/1511111041520504832/", "cobalt"],
    ["1511107047762952263", "Norway", "nameplates/norway/1511107047762952263/", "berry"],
    ["1511103317466546186", "Panama", "nameplates/panama/1511103317466546186/", "cobalt"],
    ["1511105439645827132", "Paraguay", "nameplates/paraguay/1511105439645827132/", "crimson"],
    ["1511109357654249522", "Portugal", "nameplates/portugal/1511109357654249522/", "clover"],
    ["1511115982754676798", "Qatar", "nameplates/qatar/1511115982754676798/", "white"],
    ["1511115514011975770", "Saudi Arabia", "nameplates/saudi_arabia/1511115514011975770/", "forest"],
    ["1511110083675688960", "Scotland", "nameplates/scotland/1511110083675688960/", "sky"],
    ["1511101778093936660", "Senegal", "nameplates/senegal/1511101778093936660/", "clover"],
    ["1511102054888640522", "South Africa", "nameplates/south_africa/1511102054888640522/", "black"],
    ["1511110865053810779", "South Korea", "nameplates/south_korea/1511110865053810779/", "white"],
    ["1511107952998612992", "Spain", "nameplates/spain/1511107952998612992/", "crimson"],
    ["1511107180915462164", "Sweden", "nameplates/sweden/1511107180915462164/", "cobalt"],
    ["1511110251452170270", "Switzerland", "nameplates/switzerland/1511110251452170270/", "crimson"],
    ["1510049538755399832", "Tunisia", "nameplates/tunisia/1510049538755399832/", "crimson"],
    ["1511107360129810443", "Turkey", "nameplates/turkey/1511107360129810443/", "crimson"],
    ["1511102779819687956", "United States", "nameplates/united_states/1511102779819687956/", "cobalt"],
    ["1511105682449891551", "Uruguay", "nameplates/uruguay/1511105682449891551/", "cobalt"],
    ["1511116141207224533", "Uzbekistan", "nameplates/uzbekistan/1511116141207224533/", "teal"],
    ["1510037621525712987", "North America", "nameplates/north_america/1510037621525712987/", "crimson"],
    ["1510044927902613534", "South America", "nameplates/south_america/1510044927902613534/", "lemon"],
    ["1510045681497407507", "Western Europe", "nameplates/western_europe/1510045681497407507/", "berry"],
    ["1509978210077511810", "North Africa", "nameplates/north_africa/1509978210077511810/", "bubble_gum"],
    ["1509976037667246280", "Sub-Saharan Africa", "nameplates/sub-saharan_africa/1509976037667246280/", "clover"],
    ["1508884453253058570", "Elysian Tides", "nameplates/elysian_falls/1508884453253058570/", "cobalt"],
    ["1508885053982249011", "Falling Stars", "nameplates/falling_stars/1508885053982249011/", "cobalt"],
    ["1508884866584940604", "Midnight Mantas", "nameplates/midnight_mantas/1508884866584940604/", "cobalt"],
    ["1506049874590699751", "Spray Doodles", "nameplates/spray_doodles/1506049874590699751/", "cobalt"],
    ["1503449694154784788", "Mando", "nameplates/mando/1503449694154784788/", "forest"],
    ["1503449959297585233", "Grogu", "nameplates/grogu/1503449959297585233/", "forest"],
    ["1503450171587956917", "Mando and Grogu", "nameplates/mando_and_grogu/1503450171587956917/", "cobalt"],
    ["1500910258757828618", "Sweetheart Charm", "nameplates/sweetheart_charm/1500910258757828618/", "sky"],
    ["1500910067719999579", "Cosmic Guardian", "nameplates/cosmic_guardian/1500910067719999579/", "violet"],
    ["1498447721600909352", "Ichi-Nyan", "nameplates/ichi-nyan/1498447721600909352/", "bubble_gum"],
    ["1498447882569908435", "Cherry Surprise", "nameplates/cherry_surprise/1498447882569908435/", "crimson"],
    ["1498448010940780834", "Banana Bliss", "nameplates/banana_bliss/1498448010940780834/", "cobalt"],
    ["1495806356999897240", "Cloud Nine", "nameplates/cloud_nine/1495806356999897240/", "sky"],
    ["1495806574269038713", "Star Struck", "nameplates/star_struck/1495806574269038713/", "cobalt"],
    ["1495807012888379624", "Toasty", "nameplates/toasty/1495807012888379624/", "crimson"],
    ["1495807265175900180", "Pitter Patter", "nameplates/pitter_patter/1495807265175900180/", "forest"],
    ["1493345090855370752", "Busy Bee", "nameplates/busy_bee/1493345090855370752/", "sky"],
    ["1493345236531806338", "Ladybug Luau", "nameplates/ladybug_luau/1493345236531806338/", "forest"],
    ["1493345497526567033", "Roly Poly (Pink)", "nameplates/roly_poly/1493345497526567033/", "sky"],
    ["1493348343114371343", "Roly Poly (Blue)", "nameplates/roly_poly/1493348343114371343/", "sky"],
    ["1493348343999500489", "Roly Poly (Orange)", "nameplates/roly_poly/1493348343999500489/", "sky"],
    ["1493348788713033878", "Glowies", "nameplates/glowies/1493348788713033878/", "sky"],
    ["1488244924066566185", "Hello Kitty", "nameplates/hello_kitty/1488244924066566185/", "bubble_gum"],
    ["1488245478213816320", "Cinnamoroll", "nameplates/cinnamoroll/1488245478213816320/", "violet"],
    ["1488245189482123364", "Pompompurin", "nameplates/pompompurin/1488245189482123364/", "sky"],
    ["1488245817364975626", "Kuromi x My Melody", "nameplates/kuromi_x_my_melody/1488245817364975626/", "bubble_gum"],
    ["1488245662947475506", "Pochacco", "nameplates/pochacco/1488245662947475506/", "sky"],
    ["1488246136585060452", "gudetama", "nameplates/gudetama/1488246136585060452/", "crimson"],
    ["1488245996054904983", "Chococat", "nameplates/chococat/1488245996054904983/", "sky"],
    ["1488246309197713542", "Badtz-maru", "nameplates/badtz-maru/1488246309197713542/", "violet"],
    ["1483916313100288191", "K-Heart (Base)", "nameplates/k-heart/1483916313100288191/", "cobalt"],
    ["1483917086735728660", "K-Heart (Light)", "nameplates/k-heart/1483917086735728660/", "berry"],
    ["1483917314444492921", "K-Heart (Medium)", "nameplates/k-heart/1483917314444492921/", "teal"],
    ["1483917515854844046", "K-Heart (Dark)", "nameplates/k-heart/1483917515854844046/", "white"],
    ["1483917760194154506", "Clappy Feet (Base)", "nameplates/clappy_feet/1483917760194154506/", "cobalt"],
    ["1483918019792076830", "Clappy Feet (Light)", "nameplates/clappy_feet/1483918019792076830/", "berry"],
    ["1483918220397379794", "Clappy Feet (Medium)", "nameplates/clappy_feet/1483918220397379794/", "teal"],
    ["1483918626514927627", "Clappy Feet (Dark)", "nameplates/clappy_feet/1483918626514927627/", "white"],
    ["1481390594810183700", "Spider-Man vs. Venom", "nameplates/spider-man_vs._venom/1481390594810183700/", "crimson"],
    ["1481389353774354442", "Spider-Man (No Logo)", "nameplates/spider-man/1481389353774354442/", "crimson"],
    ["1481388758455550114", "Spider-Man (Logo)", "nameplates/spider-man/1481388758455550114/", "crimson"],
    ["1481390337778913401", "Venom (No Logo)", "nameplates/venom/1481390337778913401/", "cobalt"],
    ["1481389947515830282", "Venom (Logo)", "nameplates/venom/1481389947515830282/", "cobalt"],
    ["1519009618574053668", "Lily of the Valley", "nameplates/lily_of_the_valley/1519009618574053668/", "violet"],
    ["1519013946659442789", "Butterfly Burst", "nameplates/butterfly_burst/1519013946659442789/", "berry"],
    ["1519015238345822428", "Dream Hop", "nameplates/dream_hop/1519015238345822428/", "violet"],
    ["1519015716097888296", "Enchanted Cosmos", "nameplates/enchanted_cosmos/1519015716097888296/", "berry"],
    ["1478148370827710649", "Lucky Bunny", "nameplates/lucky_bunny/1478148370827710649/", "clover"],
    ["1478148579322364150", "Lucky Clover", "nameplates/lucky_clover/1478148579322364150/", "teal"],
    ["1471909787355840626", "Mickey Twinkle Star", "nameplates/mickey_twinkle_star/1471909787355840626/", "violet"],
    ["1471910272783482993", "Minnie True Love", "nameplates/minnie_true_love/1471910272783482993/", "crimson"],
    ["1471910608386392136", "Donald Splish Splash", "nameplates/donald_splish_splash/1471910608386392136/", "sky"],
    ["1471910867741179967", "Daisy Dream Bubbles", "nameplates/daisy_dream_bubbles/1471910867741179967/", "bubble_gum"],
    ["1471911196448784704", "Goofy Happy Tune", "nameplates/goofy_happy_tune/1471911196448784704/", "clover"],
    ["1471911380490780703", "Pluto Playful Friend", "nameplates/pluto_playful_friend/1471911222382428362/", "clover"],
    ["1459194821372805192", "Love Meter", "nameplates/love_xp/love_meter/", "bubble_gum"],
    ["1459194821397971065", "Mischief Meter", "nameplates/love_xp/mischief_meter/", "cobalt"],
    ["1459194821427331220", "Hunny Bunnies", "nameplates/love_xp/hunny_bunnies/", "bubble_gum"],
    ["1459194821456691393", "Lone Wolf", "nameplates/love_xp/lone_wolf/", "cobalt"],
    ["1459194821490245734", "Cutesy Bow", "nameplates/love_xp/cutesy_bow/", "bubble_gum"],
    ["1459194821519605784", "Lil Stinker", "nameplates/love_xp/lil_stinker/", "sky"],
    ["1465519264755617887", "Crimson Stallion", "nameplates/crimson_stallion/1465519264755617887/", "crimson"],
    ["1465519580016410746", "Blossoming Branch", "nameplates/blossoming_branch/1465519580016410746/", "bubble_gum"],
    ["1465519789958234259", "Lotus Lanterns", "nameplates/lotus_lanterns/1465519789958234259/", "bubble_gum"],
    ["1469126030559023146", "Hot Dog", "nameplates/hot_dog/1469125811671142563/", "teal"],
    ["1462116614077022469", "Dark Roses (Nightshade)", "nameplates/gothica/dark_roses/", "cobalt"],
    ["1526654942931320952", "Dark Roses (Black)", "nameplates/dark_roses/1526654942931320952/", "black"],
    ["1526655777350221995", "Dark Roses (White)", "nameplates/dark_roses/1526655777350221995/", "black"],
    ["1526656194121568256", "Dark Roses (Blue)", "nameplates/dark_roses/1526656194121568256/", "cobalt"],
    ["1462116614106382346", "Gothic Arches", "nameplates/gothica/gothic_arches/", "cobalt"],
    ["1462116614131548265", "Nevermore", "nameplates/gothica/nevermore/", "white"],
    ["1461062060229132369", "Sunlit Radiance", "nameplates/tarot/sunlit_radiance/", "crimson"],
    ["1461062060254298326", "Hermit's Lantern", "nameplates/tarot/hermits_lantern/", "clover"],
    ["1461062060279464048", "Tower's Strike", "nameplates/tarot/towers_strike/", "cobalt"],
    ["1461062060300435722", "Manifesting Magic", "nameplates/tarot/manifesting_magic/", "crimson"],
    ["1458483484598337682", "Dream Waves", "nameplates/slumber_party/dream_waves/", "cobalt"],
    ["1458472704524156959", "Moon Bloom", "nameplates/slumber_party/moon_bloom/", "berry"],
    ["1458472704557584465", "Star Drift", "nameplates/slumber_party/star_drift/", "violet"],
    ["1447654090661302343", "Aries", "nameplates/zodiac/aries/", "crimson"], ["1447654090736799915", "Taurus", "nameplates/zodiac/taurus/", "forest"],
    ["1447654090816491530", "Gemini", "nameplates/zodiac/gemini/", "berry"], ["1447654090921349235", "Cancer", "nameplates/zodiac/cancer/", "cobalt"],
    ["1447654091026206894", "Leo", "nameplates/zodiac/leo/", "lemon"], ["1447654091097509950", "Virgo", "nameplates/zodiac/virgo/", "lemon"],
    ["1447654091173007401", "Libra", "nameplates/zodiac/libra/", "cobalt"], ["1447654091240116366", "Scorpio", "nameplates/zodiac/scorpio/", "violet"],
    ["1447654091311419392", "Sagittarius", "nameplates/zodiac/sagittarius/", "bubble_gum"],
    ["1447654091390980227", "Capricorn", "nameplates/zodiac/capricorn/", "teal"],
    ["1447654091470802965", "Aquarius", "nameplates/zodiac/aquarius/", "violet"], ["1447654091575660544", "Pisces", "nameplates/zodiac/pisces/", "sky"],
    ["1447609133011304529", "Woodsprite", "nameplates/gargamel/woodsprite/", "violet"],
    ["1447609132793200733", "Pandoran Seas (Squid)", "nameplates/gargamel/pandoran_seas_squid/", "sky"],
    ["1447609132801593527", "Pandoran Seas (Ilu)", "nameplates/gargamel/pandoran_seas_ilu/", "sky"],
    ["1432550258357043320", "Cosmic Twilight Flow (Amethyst)", "nameplates/cosmos/cosmic_twilight_flow_amethyst/", "violet"],
    ["1432550258365435934", "Cosmic Twilight Flow (Beryl)", "nameplates/cosmos/cosmic_twilight_flow_beryl/", "sky"],
    ["1437881613903069387", "Light Wall (Red)", "nameplates/peanut/light_wall_red/", "crimson"],
    ["1437881614159056979", "Light Wall (Blue)", "nameplates/peanut/light_wall_blue/", "cobalt"],
    ["1437881614180028526", "The Grid Fireworks", "nameplates/peanut/the_grid_fireworks/", "sky"],
    ["1437881614205194352", "Encom Grid", "nameplates/peanut/encom_grid/", "sky"],
    ["1428438925021548544", "Yuji Itadori", "nameplates/plastic/yuji_itadori/", "crimson"],
    ["1428438925046714408", "Satoru Gojo", "nameplates/plastic/satoru_gojo/", "cobalt"],
    ["1428438925067817093", "Ryomen Sukuna", "nameplates/plastic/ryomen_sukuna/", "crimson"],
    ["1420045363141672971", "Autumn Breeze", "nameplates/woodland_friends/autumn_breeze/", "cobalt"],
    ["1420045363171033128", "Petal Bloom", "nameplates/woodland_friends/petal_bloom/", "sky"],
    ["1420045363196199065", "Hoppy Boi's Perch", "nameplates/woodland_friends/hoppy_bois_perch/", "bubble_gum"],
    ["1420225379284553810", "Encore! (Orange)", "nameplates/its_showtime/encore_orange/", "lemon"],
    ["1420225379293204593", "Encore! (Teal)", "nameplates/its_showtime/encore_teal/", "teal"],
    ["1417311919429128312", "Berry Bunny", "nameplates/nameplate_bonanza/berry_bunny/", "berry"],
    ["1417311919454425269", "The Same Duck", "nameplates/nameplate_bonanza/the_same_duck/", "forest"],
    ["1417311919378796554", "Starfall Tides (Nightshade)", "nameplates/nameplate_bonanza/starfall_tides_nightshade/", "berry"],
    ["1417311919513014323", "Starfall Tides (Rose)", "nameplates/nameplate_bonanza/starfall_tides_rose/", "bubble_gum"],
    ["1417311919487848619", "Starfall Tides (Void)", "nameplates/nameplate_bonanza/starfall_tides_void/", "violet"],
    ["1417311919555215471", "Starlight Whales", "nameplates/nameplate_bonanza/starlight_whales/", "violet"],
    ["1417311919576055949", "Bloomling", "nameplates/nameplate_bonanza/bloomling/", "bubble_gum"],
    ["1417311919601221703", "Sproutling", "nameplates/nameplate_bonanza/sproutling/", "clover"],
    ["1417311919399895081", "Twilight (Fuchsia)", "nameplates/nameplate_bonanza/twilight_fuchsia/", "bubble_gum"],
    ["1417311919643299840", "Twilight (Dusk)", "nameplates/nameplate_bonanza/twilight_dusk/", "white"],
    ["1417311919664005231", "Cosmic Storm", "nameplates/nameplate_bonanza/cosmic_storm/", "violet"],
    ["1417311919689170984", "Planet Rings", "nameplates/nameplate_bonanza/planet_rings/", "cobalt"],
    ["1417311919714336808", "Fairies", "nameplates/nameplate_bonanza/fairies/", "violet"],
    ["1417311919735308399", "Firefly Meadow", "nameplates/nameplate_bonanza/firefly_meadow/", "sky"],
    ["1417311919412347021", "Magic Hearts (Blue)", "nameplates/nameplate_bonanza/magic_hearts_blue/", "cobalt"],
    ["1417311919760474112", "Magic Hearts (Orange)", "nameplates/nameplate_bonanza/magic_hearts_orange/", "bubble_gum"],
    ["1412514944766967908", "Claptrap", "nameplates/box/claptrap/", "violet"],
    ["1412514944787808507", "Ripper Awakens", "nameplates/box/ripper_awakens/", "sky"],
    ["1412514944817168587", "Shattered Veil", "nameplates/box/shattered_veil/", "berry"],
    ["1412514944846528584", "Vault", "nameplates/box/vault/", "crimson"],
    ["1409898407920668782", "Moonlit Charm", "nameplates/lunar_eclipse/moonlit_charm/", "cobalt"],
    ["1409898407945834558", "Luna Moth", "nameplates/lunar_eclipse/luna_moth/", "bubble_gum"],
    ["1409898407971127427", "Moon Essence", "nameplates/lunar_eclipse/moon_essence/", "berry"],
    ["1427463138646954036", "Magic Mists", "nameplates/orb/magical_mist/", "cobalt"],
    ["1427463138646954035", "Infinite Swirl", "nameplates/orb/infinite_swirl/", "violet"],
    ["1394404301295714355", "Spirit Blossom Petals", "nameplates/petal/spirit_blossom_petals/", "violet"],
    ["1394404301354434671", "Yunara's Aion Er'na", "nameplates/petal/yunaras_aion_erna/", "cobalt"],
    ["1394404301396377710", "Spirit Blossom Springs", "nameplates/petal/spirit_blossom_springs/", "teal"],
    ["1387888352686112819", "Skibidi Toilet", "nameplates/paper/skibidi_toilet/", "lemon"],
    ["1387888352711278602", "TV Woman", "nameplates/paper/tv_woman/", "violet"],
    ["1387888352736313414", "Secret Agent", "nameplates/paper/secret_agent/", "forest"],
    ["1385035256058482798", "Red Dragon", "nameplates/chance/red_dragon/", "crimson"],
    ["1385035256083648542", "D20 Roll", "nameplates/chance/d20_roll/", "berry"],
    ["1385035256104620154", "Owlbear Cub", "nameplates/chance/owlbear_cub/", "bubble_gum"],
    ["1382845914192023632", "Aurora", "nameplates/nameplates_v3/aurora/", "teal"],
    ["1382845914225442886", "Bonsai", "nameplates/nameplates_v3/bonsai/", "bubble_gum"],
    ["1382845914246549535", "Under the Sea", "nameplates/nameplates_v3/under_the_sea/", "sky"],
    ["1382845914267521117", "Sun and Moon", "nameplates/nameplates_v3/sun_and_moon/", "cobalt"],
    ["1382845914292686929", "Oasis", "nameplates/nameplates_v3/oasis/", "berry"],
    ["1382845914317852693", "Touch Grass", "nameplates/nameplates_v3/touch_grass/", "sky"],
    ["1379220459203072050", "White Mana", "nameplates/spell/white_mana/", "bubble_gum"],
    ["1379220459224043560", "Blue Mana", "nameplates/spell/blue_mana/", "cobalt"],
    ["1379220459245015123", "Black Mana", "nameplates/spell/black_mana/", "violet"],
    ["1379220459265986670", "Red Mana", "nameplates/spell/red_mana/", "crimson"],
    ["1379220459286958180", "Green Mana", "nameplates/spell/green_mana/", "clover"],
    ["1377377712028516443", "Spirit Moon", "nameplates/nameplates_v2/spirit_moon/", "violet"],
    ["1377377712062074880", "Pixie Dust", "nameplates/nameplates_v2/pixie_dust/", "bubble_gum"],
    ["1377377712078848180", "Glitch", "nameplates/nameplates_v2/glitch/", "violet"],
    ["1377377712104018071", "Starfall Tides", "nameplates/nameplates_v2/starfall_tides/", "teal"],
    ["1377377712129179840", "Cozy Cat", "nameplates/nameplates_v2/cozy_cat/", "berry"],
    ["1377377712162738196", "Sword of Legend", "nameplates/nameplates_v2/sword_of_legend/", "cobalt"],
    ["1498418988202328084", "Darth Vader", "nameplates/darth_vader/1498418988202328084/", "crimson"],
    ["1498424942121848852", "Hyperspace", "nameplates/hyperspace/1498424942121848852/", "cobalt"],
    ["1498425140101386351", "Yoda", "nameplates/yoda/1498425140101386351/", "forest"],
    ["1498425791443374080", "BB-8", "nameplates/bb-8/1498425791443374080/", "lemon"],
    ["1349849614102036581", "Cherry Blossoms", "nameplates/nameplates/cherry_blossoms/", "berry"],
    ["1349849614143979540", "Cat Beans", "nameplates/nameplates/cat_beans/", "violet"],
    ["1349849614173339688", "Spirit of Spring", "nameplates/nameplates/spirit_of_spring/", "sky"],
    ["1349849614198505602", "Twilight", "nameplates/nameplates/twilight/", "cobalt"],
    ["1349849614227865711", "Koi Pond", "nameplates/nameplates/koi_pond/", "sky"],
    ["1349849614257225760", "Vengeance", "nameplates/nameplates/vengeance/", "violet"],
    ["1349849614286585866", "Cityscape", "nameplates/nameplates/cityscape/", "violet"],
    ["1349849614311751731", "Angels", "nameplates/nameplates/angels/", "bubble_gum"],
    ["1541533896326512781", "Angry", "nameplates/angry/1541533896326512781/", "crimson"]
];

// Profile frames: [shop id, name]
const FRAMES = [
    ["1574560513294078032", "Holiday Lights (Multicolor)"], ["1574863849419579483", "Holiday Lights (White)"],
    ["1574570397293088859", "A Long Winter's Nap"], ["1572015833713217556", "Hare-Raising"], ["1572016469808779296", "Never Let Go"],
    ["1572016604626292977", "Mariposa Noir"], ["1572016718832869377", "Vengeance Noir"], ["1572016811749154826", "Totality Noir"],
    ["1572016934189408297", "Moonflowers Noir"], ["1572017076632293396", "Star Chart Noir"], ["1572017170089648362", "Dragon Noir"],
    ["1564421748202410054", "Deadpool"], ["1564422284972654632", "Wolverine"], ["1564422684522188830", "Deadpool Mask"],
    ["1564422476820258846", "Wolverine Mask"], ["1556803891289526392", "The Entity"], ["1556809649808736266", "Dark Moon"],
    ["1561806070656270466", "Alebrije"], ["1545193750261923880", "Leopard Print"], ["1545193867710562406", "Alt Raccoon"],
    ["1551647831360671905", "Tilcayo"], ["1545538607811534988", "Leafy Loaf"], ["1545538988813844600", "Autumn Garden"],
    ["1544103549892300830", "Pearly Pop"], ["1541464541966114826", "Bare Branches"], ["1541464049919983667", "Moonflowers"],
    ["1541462746032381982", "Devil's Thorns"], ["1538992680552636548", "Rose Filigree"], ["1533925498961264871", "Lord of the Dead (Blue)"],
    ["1533925887098224730", "Lord of the Dead (Red)"], ["1531413285243719880", "Totality"], ["1531413463623139328", "Solar Crown"],
    ["1526697977513509007", "Berry Bunny"], ["1524190883036266636", "Star Chart"], ["1526698360080306276", "Ocean"],
    ["1524191647854891039", "Bunny Bliss"], ["1524191448898080929", "Precious Metal"], ["1524192423260061706", "Fantasy Galaxy (Pink)"],
    ["1524193178586972441", "Fantasy Galaxy (Blue)"], ["1524193380492509345", "Fantasy Galaxy (White)"], ["1527085511544410274", "Encore"],
    ["1524512219298267187", "Prism Edge (Blue)"], ["1524512601827180624", "Prism Edge (Pink)"], ["1524193825130811604", "Lofi Skyline"],
    ["1526704581168468161", "Ribbit"], ["1491907428344795276", "Meow Meow Cat (White)"], ["1522378878083924051", "Meow Meow Cat (Black)"],
    ["1522381656684761098", "Meow Meow Cat (Gray)"], ["1522380815538065549", "Meow Meow Cat (Orange)"], ["1511908350324113478", "Mariposa (Pink)"],
    ["1517301132211388507", "Mariposa (Blue)"], ["1517303399799062668", "Mariposa (White)"], ["1491910305603911881", "Dark Roses (Nightshade)"],
    ["1511834130294247555", "Dark Roses (Black)"], ["1511834131242287195", "Dark Roses (White)"], ["1515124557290410204", "Dark Roses (Blue)"],
    ["1484726324580061191", "Crystals (Amethyst)"], ["1509183143905857589", "Crystals (Aquamarine)"], ["1509183144786657413", "Crystals (Peridot)"],
    ["1509183145751220377", "Crystals (Carnelian)"], ["1491910929141727413", "Neon Chaos (Green)"], ["1511869969921609874", "Neon Chaos (Purple)"],
    ["1511871218633146408", "Neon Chaos (Blue)"], ["1506402031986802930", "Dragon (Jade)"], ["1519071720672329779", "Dragon (Rose)"],
    ["1519072339185369239", "Dragon (Sapphire)"], ["1519072056560455851", "Dragon (Ruby)"], ["1484726324592640056", "Vengeance (Pink)"],
    ["1507152062134358176", "Vengeance (Blue)"], ["1507152063078072454", "Vengeance (Orange)"], ["1491911825837785238", "Pond Pals"],
    ["1493974583311859733", "Starlight Kingdom"], ["1491908830844424302", "Sakura Spring"], ["1489398661619384321", "Retro Futurism"],
    ["1489396533643448380", "Kawaii Cat"], ["1489399523238477855", "Dimensional Divide"], ["1484726324592640058", "Tiger Guardian"],
    ["1527812336750952489", "Tropical Symphony"], ["1551750127218073670", "Wraithling"], ["1551750280960286770", "Always Watching"],
    ["1536491679949922304", "Spider-Man"], ["1536492428268281996", "Spider-Man's Web"], ["1536492991093678183", "Venom"],
    ["1536493354450288680", "Symbiote"]
];

const DECORATION_PICTURES = new Map(DECORATIONS.map(([sku, , picture]) => [sku, picture]));
const NAMEPLATE_BY_SKU = new Map(NAMEPLATES.map(([sku, , folder, palette]) => [sku, { folder, palette }]));

// Display name fonts and effects with Discord's ids, in its picker's order
const NAME_FONTS = [
    ["Default", 11], ["Zilla Slab", 12], ["Cherry Bomb", 3], ["Chicle", 4], ["Museo Moderno", 6], ["Neo Castel", 7], ["Pixelify", 8],
    ["Sinistre", 10], ["Playpen Sans", 13], ["Orbitron", 14], ["New Rocker", 15], ["Kalam", 16]
];
const NAME_EFFECTS = [["Solid", 1], ["Gradient", 2], ["Neon", 3], ["Toon", 4], ["Pop", 5], ["Glow", 6], ["Prism", 7], ["Gummy", 8]];
const DEFAULT_FONT = 11;
const DEFAULT_EFFECT = 1;
const DEFAULT_NAME_COLOR = 0x9ccbff;

function decorationPicture(value, image) {
    if (/^(a_)?[0-9a-f]{32}$/.test(value)) return value;
    const picture = DECORATION_PICTURES.get(value);
    if (picture) return picture;
    return SNOWFLAKE.test(value) ? image(`https://cdn.discordapp.com/media/v1/collectibles-shop/${value}/static`) : null;
}

// The page gets settings back sorted by key, so each one carries its position
let place = 0;
const onPage = (section, setting) => ({ page: "profile", section, order: place++, ...setting });
const choiceList = (labels, none = "None") => [{ label: none, value: -1 }, ...labels.map((label, index) => ({ label, value: index }))];
const shopList = rows => [{ label: "None", value: "" }, ...rows.map(([sku, name]) => ({ label: name, value: sku }))];
const PICTURE_NOTE = "Discord CDN image link (cdn.discordapp.com or media.discordapp.net).";
const PROFILE_SETTINGS = {
    username: onPage("Profile", { type: "string", default: "", description: "Username", placeholder: "my_username_00", icon: "Pencil" }),
    globalName: onPage("Profile", { type: "string", default: "", description: "Display name", placeholder: "My Name", icon: "PencilSparkle" }),
    avatar: onPage("Profile", { type: "string", default: "", description: "Profile picture", placeholder: "https://cdn.discordapp.com/…", note: PICTURE_NOTE, icon: "Image" }),
    banner: onPage("Profile", { type: "string", default: "", description: "Banner", placeholder: "https://cdn.discordapp.com/…", note: PICTURE_NOTE, icon: "ImageSparkle" }),
    nitro: onPage("Profile", { type: "boolean", default: false, description: "Simulate Nitro", note: "Turns on the two-color profile", icon: "NitroWheel" }),
    bio: onPage("About me", { type: "string", default: "", description: "Bio", placeholder: "Something about you" }),
    pronouns: onPage("About me", { type: "string", default: "", description: "Pronouns", placeholder: "he/him" }),
    accentColor: onPage("Profile colors", { type: "color", default: "", description: "Primary color", placeholder: "Not set" }),
    accentColor2: onPage("Profile colors", { type: "color", default: "", description: "Accent color", placeholder: "Same as the primary", note: "Two-color profiles fade from the primary color into this one" }),
    decorationAsset: onPage("Decorations and effects", { type: "select", default: "", description: "Avatar decoration", noun: "decorations", options: shopList(DECORATIONS) }),
    profileEffectId: onPage("Decorations and effects", { type: "select", default: "", description: "Profile effect", noun: "profile effects", options: shopList(EFFECTS) }),
    nameplate: onPage("Decorations and effects", { type: "select", default: "", description: "Nameplate", noun: "nameplates", note: "Shown behind your name in the member list and DMs", options: shopList(NAMEPLATES) }),
    profileFrameId: onPage("Decorations and effects", { type: "select", default: "", description: "Profile frame", noun: "frames", note: "Endcord users on the regular desktop app see it. Phoenix doesn't draw frames yet.", options: shopList(FRAMES) }),
    nameFont: onPage("Display name style", { type: "select", default: -1, description: "Font", options: [{ label: "None", value: -1 }, ...NAME_FONTS.map(([label, value]) => ({ label, value }))] }),
    nameEffect: onPage("Display name style", { type: "select", default: -1, description: "Effect", options: [{ label: "None", value: -1 }, ...NAME_EFFECTS.map(([label, value]) => ({ label, value }))] }),
    nameColor1: onPage("Display name style", { type: "color", default: "", description: "Color", placeholder: "#9ccbff" }),
    nameColor2: onPage("Display name style", { type: "color", default: "", description: "Second color", placeholder: "Not set", note: "Used by Gradient, Glow and Prism" }),
    ...Object.fromEntries(BADGES.map(badge => [badge.key, onPage("Badges", { type: "boolean", default: false, description: badge.label, icon: badge.symbol })])),
    nitroLevel: onPage("Badges", { type: "select", default: -1, description: "Nitro", options: choiceList(NITRO_LEVELS.map(([label]) => label)) }),
    nitroSince: onPage("Badges", { type: "string", default: "", description: "Nitro date", placeholder: "2020-01-31", note: "The date on the Nitro badge. Leave empty to match the level.", icon: "Calendar" }),
    boostLevel: onPage("Badges", { type: "select", default: -1, description: "Server Booster", options: choiceList(BOOST_LEVELS.map(([label]) => label)) }),
    oldName: onPage("Badges", { type: "string", default: "", description: "Old username", placeholder: "name#1234", note: "Adds the Originally known as badge", icon: "Clock" }),
    quest: onPage("Badges", { type: "boolean", default: false, description: "Completed a quest", icon: "Quests" }),
    meadow: onPage("Badges", { type: "boolean", default: false, description: "Last Meadow Online", icon: "Star" }),
    orbs: onPage("Badges", { type: "boolean", default: false, description: "Orbs — Apprentice", icon: "Orbs" }),
    gift: onPage("Badges", { type: "select", default: "", description: "Gifting",
        options: [{ label: "None", value: "" }, ...GIFT_IDS.map(id => ({ label: SPECIAL_BADGES[id].label.replace("Gifting — ", ""), value: id }))] }),
    ...Object.fromEntries(TIERED_BADGES.map(type => [`tier_${type.key}`,
        onPage("Badges", { type: "select", default: -1, description: type.label, options: choiceList(type.tiers.map(([label]) => label)) })])),
    createdAt: onPage("Account", { type: "string", default: "", description: "Member since", placeholder: "2015-05-13", note: "The Discord join date on your profile", icon: "Calendar" })
};

const color = value => {
    const match = /^#?([0-9a-f]{6})$/i.exec(String(value ?? "").trim());
    return match ? parseInt(match[1], 16) : undefined;
};
const trimmed = value => String(value ?? "").trim();

function profileFromSettings(s) {
    const data = {};
    for (const key of ["username", "globalName", "bio", "pronouns", "oldName"]) {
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
    for (const key of ["decorationAsset", "profileEffectId", "profileFrameId"]) {
        const sku = matching(trimmed(s[key]), SNOWFLAKE);
        if (sku) data[key] = sku;
    }
    const plate = NAMEPLATE_BY_SKU.get(trimmed(s.nameplate));
    if (plate) {
        data.nameplate = { skuId: trimmed(s.nameplate), asset: plate.folder };
        if (plate.palette) data.nameplate.palette = plate.palette;
    }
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
    const font = Number.isInteger(s.nameFont) && s.nameFont >= 0 ? s.nameFont : undefined;
    const effect = Number.isInteger(s.nameEffect) && s.nameEffect >= 0 ? s.nameEffect : undefined;
    if (font !== undefined || effect !== undefined) {
        const colors = [color(s.nameColor1), color(s.nameColor2)].filter(value => value !== undefined);
        data.displayNameStyles = { fontId: font ?? DEFAULT_FONT, effectId: effect ?? DEFAULT_EFFECT, colors: colors.length ? colors : [DEFAULT_NAME_COLOR] };
    }
    return data;
}

// Discord's badge order, as in Endcord's buildUserBadgesArray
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

// Badges added by other plugins (GlobalBadges) use ecec stand-in hashes
const fromPlugins = badges => (Array.isArray(badges) ? badges : []).filter(entry => typeof entry?.icon === "string" && entry.icon.startsWith("ecec"));

export default definePlugin({
    apiVersion: 2,
    name: "Custom Profile",
    description: "Customize your avatar, banner, bio and badges in Endcord.",
    authors: [{ name: "rootpoi" }],
    version: "2.0.0",
    category: "social",
    tags: ["popular", "Customization", "Appearance"],
    permissions: ["gateway-read", "gateway-write", "requests", "discord-api", "net", "users", "clipboard", "open", "ui-actions"],
    restartNeeded: true,
    settings: {
        showOthers: { type: "boolean", default: false, description: "Show other Endcord users' custom profiles", order: -3 },
        allowDiscordApi: { type: "boolean", default: false, description: "Allow Discord API for profiles", order: -2, note: "Read #profiles history and post shared profiles as your signed-in account. Off by default; only the Endcord profiles channel is allowed." },
        mirror: {
            type: "string", default: "", description: "Profiles mirror", order: -1, placeholder: "Off",
            note: "Load shared profiles from this URL. Leave blank to disable."
        },
        ...PROFILE_SETTINGS
    },
    actions: {
        open: { label: "Open Custom Profile", description: "Edit your profile and badges", opens: "profile", page: "profile", alsoInSettings: true, order: 0 },
        share: { label: "Share with other Endcord users", description: "Post your profile in #profiles", page: "profile", primary: true, saves: true, alsoInSettings: true, order: 1 },
        refresh: { label: "Refresh shared profiles", description: "Read #profiles again for new and changed profiles", page: "profile", order: 2 },
        join: { label: "Join Endcord server", description: "Profiles are shared in #profiles on the Endcord server", page: "profile", order: 3 }
    },
    start(ctx) {
        // user id -> { m: message id, d: data }. Sanitized again on load since the file can be edited by hand
        let savedRaw = ctx.storage.get("shared");
        let saved = null;
        if (typeof savedRaw === "string") {
            try {
                saved = JSON.parse(savedRaw);
            } catch {}
        } else if (savedRaw && typeof savedRaw === "object") {
            saved = savedRaw;
        }
        const migrateStorage = typeof savedRaw === "object" && savedRaw !== null;
        const cache = { channel: PROFILES_CHANNEL_ID, newest: null, fullAt: 0, profiles: {} };
        if (saved?.profiles && saved.channel === PROFILES_CHANNEL_ID) {
            cache.newest = typeof saved.newest === "string" && SNOWFLAKE.test(saved.newest) ? saved.newest : null;
            cache.fullAt = Number.isFinite(saved.fullAt) ? saved.fullAt : 0;
            for (const [id, entry] of Object.entries(saved.profiles)) {
                const data = sanitizeShared(entry?.d);
                if (data && SNOWFLAKE.test(id) && typeof entry.m === "string" && SNOWFLAKE.test(entry.m)) cache.profiles[id] = { m: entry.m, d: data };
            }
        }
        savedRaw = null;
        saved = null;
        // Kept as one JSON string: the storage bridge would otherwise keep a second parsed copy of thousands of profiles
        const save = () => ctx.storage.set("shared", JSON.stringify(cache));
        if (migrateStorage) save();
        const applied = new Map();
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

        // Like Endcord, the display name is only overridden for your own account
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
            const decoration = data.decorationAsset && decorationPicture(data.decorationAsset, image);
            if (decoration) fields.avatar_decoration_data = { asset: decoration, sku_id: data.decorationAsset, expires_at: null };
            if (data.nameplate) {
                const { skuId, asset: path, label, palette } = data.nameplate;
                fields.collectibles = { nameplate: { sku_id: skuId, asset: path, label: label ?? "", palette: palette ?? "", expires_at: null } };
            }
            if (data.displayNameStyles) {
                const { fontId, effectId, colors } = data.displayNameStyles;
                fields.display_name_styles = { font_id: fontId, effect_id: effectId, colors };
            }
            // The loader keeps this one for the Member Since date and leaves it out of user objects
            if (data.createdAt) fields.member_since = Date.parse(`${data.createdAt}T12:00:00Z`);
            return fields;
        };

        // Profiles are applied a batch at a time: thousands of them must not hit the 50 ms timer budget at once.
        const pending = new Set();
        let applyTimer = null;
        let applyAll = true;
        let ownPending = true;
        const applyFields = (userId, fields) => {
            const empty = !fields || Object.keys(fields).length === 0;
            const json = empty ? "" : JSON.stringify(fields);
            const laid = applied.get(userId);
            if (laid && laid.json === json) return;
            if (laid) {
                laid.dispose();
                applied.delete(userId);
            }
            if (!empty) applied.set(userId, { json, dispose: ctx.ui.overrideUser(userId, fields) });
        };
        const applyOwn = () => {
            ownPending = false;
            const own = mine();
            applyFields("@me", own ? userFields(own, true) : null);
        };
        const applyUser = userId => {
            if (isMe(userId)) return;
            const entry = ctx.settings.showOthers ? cache.profiles[userId] : null;
            applyFields(userId, entry ? userFields(entry.d, false) : null);
        };
        const scheduleApply = () => {
            if (applyTimer === null) applyTimer = setTimeout(runApply, 0);
        };
        const runApply = () => {
            applyTimer = null;
            if (ownPending) applyOwn();
            if (applyAll) {
                applyAll = false;
                if (ctx.settings.showOthers) {
                    for (const userId of Object.keys(cache.profiles)) if (!isMe(userId)) pending.add(userId);
                } else {
                    for (const userId of applied.keys()) if (userId !== "@me") pending.add(userId);
                }
            }
            let done = 0;
            for (const userId of pending) {
                pending.delete(userId);
                applyUser(userId);
                if (++done >= MIRROR_BATCH) break;
            }
            if (pending.size || applyAll || ownPending) scheduleApply();
        };
        const queueApply = all => {
            if (all) applyAll = true;
            if (applyAll) {
                const count = ctx.settings.showOthers ? Object.keys(cache.profiles).length : applied.size;
                if (count > 2 * MIRROR_BATCH) {
                    if (ownPending) applyOwn();
                    scheduleApply();
                    return;
                }
            } else if (pending.size > MIRROR_BATCH) {
                scheduleApply();
                return;
            }
            runApply();
        };
        queueApply(true);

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
            // Custom badges replace the real ones, other plugins' badges stay
            if (hasCustomBadgesConfigured(data)) changed.badges = [...badgesOf(data, image), ...fromPlugins(body.badges)];
            if (data.oldName) changed.legacy_username = data.oldName;
            changed.user_profile = profile;
            return { body: changed };
        });

        const newer = (a, b) => (a.length !== b.length ? a.length > b.length : a > b);
        const acceptData = (author, id, data) => {
            const current = cache.profiles[author];
            if (current && newer(current.m, id)) return false;
            // The same message id is read again on purpose: it may be an edit, or carry fresh attachment URLs
            if (current && current.m === id && JSON.stringify(current.d) === JSON.stringify(data)) return false;
            cache.profiles[author] = { m: id, d: data };
            if (isMe(author)) {
                ctx.storage.set("published", { f: fingerprint(data), m: id });
            } else {
                pending.add(author);
            }
            return true;
        };
        const accept = (author, id, content, attachments) => {
            const current = cache.profiles[author];
            if (current && newer(current.m, id)) return false;
            const data = readProfileMessage(content, attachments);
            if (!data) return false;
            return acceptData(author, id, data);
        };
        const take = message => {
            if (message?.channel_id !== PROFILES_CHANNEL_ID || !message.author?.id || typeof message.content !== "string") return false;
            if (!SNOWFLAKE.test(String(message.id))) return false;
            if (!ctx.settings.showOthers && !isMe(message.author.id)) return false;
            if (cache.newest == null || newer(message.id, cache.newest)) cache.newest = message.id;
            return accept(message.author.id, message.id, message.content, message.attachments);
        };
        const onMessage = message => {
            if (take(message)) {
                save();
                queueApply();
            }
        };
        ctx.gateway.on("MESSAGE_CREATE", onMessage);
        ctx.gateway.on("MESSAGE_UPDATE", onMessage);
        const forget = author => {
            delete cache.profiles[author];
            if (isMe(author)) ctx.storage.set("published", { f: fingerprint(null) });
            else pending.add(author);
        };
        const dropMessages = (channel, ids) => {
            if (channel !== PROFILES_CHANNEL_ID) return;
            const gone = new Set(ids);
            let changed = false;
            for (const [author, entry] of Object.entries(cache.profiles)) {
                if (!gone.has(entry.m)) continue;
                forget(author);
                changed = true;
            }
            if (changed) {
                save();
                queueApply();
            }
        };
        // Intercepts, not listeners: MessageLogger turns deletes into edits before listeners would see them
        ctx.gateway.intercept("MESSAGE_DELETE", deletion => {
            dropMessages(deletion?.channel_id, [deletion?.id]);
        });
        ctx.gateway.intercept("MESSAGE_DELETE_BULK", bulk => {
            dropMessages(bulk?.channel_id, Array.isArray(bulk?.ids) ? bulk.ids : []);
        });

        // Reads the whole channel through Discord as the signed-in user, so profiles shared before this computer
        // started show too. Anything missing from a complete read was deleted. Applied in batches to stay under the
        // plugin time limit.
        const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
        const apiRequest = async request => {
            let answer = null;
            for (let attempt = 0; attempt < 5; attempt++) {
                answer = await ctx.discord.request(request);
                if (answer.status !== 429 && answer.status < 500) return answer;
                if (attempt === 4) return answer;
                const retryAfter = Number(answer.body?.retry_after);
                const delay = answer.status === 429
                    ? Math.min(30_000, Math.max(1_000, Number.isFinite(retryAfter) ? retryAfter * 1000 : 1_000 * 2 ** attempt))
                    : Math.min(10_000, 1_000 * 2 ** attempt);
                await sleep(delay);
            }
            return answer;
        };
        const fetchPage = async query => {
            const answer = await apiRequest({ method: "GET", path: `/channels/${PROFILES_CHANNEL_ID}/messages?limit=${PAGE_SIZE}${query}` });
            if (answer.status < 200 || answer.status >= 300) throw new Error(`HTTP ${answer.status}`);
            if (!Array.isArray(answer.body)) throw new Error("the channel answered without messages");
            return answer.body;
        };
        const postProfile = async content => {
            const answer = await apiRequest({ method: "POST", path: `/channels/${PROFILES_CHANNEL_ID}/messages`, body: { content } });
            if (answer.status < 200 || answer.status >= 300) throw new Error(`HTTP ${answer.status}`);
            return answer.body;
        };
        const fullChannelSync = async () => {
            // Latest profile message from each author in this scan, for pruning after a complete read
            const listed = new Map();
            let latest = null;
            let complete = false;
            let before = "";
            for (let count = 0; count < MOST_PAGES; count++) {
                const page = await fetchPage(before);
                let changed = false;
                for (const message of page) {
                    const id = String(message?.id ?? "");
                    const author = String(message?.author?.id ?? "");
                    if (!SNOWFLAKE.test(id)) continue;
                    if (latest === null || newer(id, latest)) latest = id;
                    if (!author || typeof message.content !== "string") continue;
                    const current = listed.get(author);
                    if (current && !newer(id, current)) continue;
                    const data = readProfileMessage(message.content, message.attachments);
                    if (!data) continue;
                    listed.set(author, id);
                    if (acceptData(author, id, data)) changed = true;
                }
                if (changed) queueApply();
                if (page.length < PAGE_SIZE) {
                    complete = true;
                    break;
                }
                const oldest = page.reduce((min, message) => {
                    const id = String(message?.id ?? "");
                    if (!SNOWFLAKE.test(id)) return min;
                    return !min || newer(min, id) ? id : min;
                }, "");
                if (!oldest || oldest === before) break;
                before = `&before=${oldest}`;
                await sleep(PAGE_DELAY);
            }
            if (latest) {
                if (complete) {
                    for (const [author, entry] of Object.entries(cache.profiles)) {
                        if (!listed.has(author) && !newer(entry.m, latest)) forget(author);
                    }
                }
                cache.fullAt = Date.now();
                if (cache.newest == null || newer(latest, cache.newest)) cache.newest = latest;
            }
            save();
            queueApply();
        };
        const incrementalChannelSync = async () => {
            let after = cache.newest;
            for (let count = 0; count < MOST_PAGES; count++) {
                const page = await fetchPage(`&after=${after}`);
                let next = after;
                let changed = false;
                for (const message of page) {
                    const id = String(message?.id ?? "");
                    if (SNOWFLAKE.test(id) && newer(id, next)) next = id;
                    if (take(message)) changed = true;
                }
                if (changed) {
                    save();
                    queueApply();
                }
                if (page.length < PAGE_SIZE || next === after) break;
                after = next;
                await sleep(PAGE_DELAY);
            }
        };
        let syncing = false;
        let syncAgain = false;
        let channelFailed = false;
        const readChannel = async force => {
            if (!ctx.settings.showOthers || !ctx.settings.allowDiscordApi) return;
            if (syncing) {
                syncAgain = true;
                return;
            }
            syncing = true;
            try {
                const full = force || !cache.newest || !cache.fullAt || Date.now() - cache.fullAt > FULL_SYNC_EVERY || cache.channel !== PROFILES_CHANNEL_ID;
                if (full) await fullChannelSync();
                else await incrementalChannelSync();
                channelFailed = false;
            } finally {
                syncing = false;
                if (syncAgain) {
                    syncAgain = false;
                    setTimeout(() => readChannel(false), 0);
                }
            }
        };
        const syncChannel = force => {
            if (!ctx.settings.allowDiscordApi) { readMirror(); return; }
            readChannel(force).catch(error => {
                if (!channelFailed) ctx.log.warn(`Couldn't read #profiles: ${error.message}`);
                channelFailed = true;
                readMirror();
            });
        };

        // The mirror has each author's newest profile message. Anything we hold that is older than the mirror and
        // not in it was deleted. Applied in batches to stay under the plugin time limit.
        let mirroring = false;
        const applyMirror = mirror => {
            if (mirroring || !mirror || mirror.version !== 1 || mirror.channel !== PROFILES_CHANNEL_ID || !Array.isArray(mirror.profiles)) return;
            const newest = typeof mirror.newest === "string" && SNOWFLAKE.test(mirror.newest) ? mirror.newest : null;
            const listed = new Map();
            for (const entry of mirror.profiles.slice(0, 50_000)) {
                const author = String(entry?.author ?? "");
                const id = String(entry?.message ?? "");
                if (!SNOWFLAKE.test(author) || !SNOWFLAKE.test(id) || typeof entry.content !== "string") continue;
                const files = Array.isArray(entry.attachments) ? entry.attachments.filter(file => typeof file?.filename === "string" && typeof file?.url === "string") : [];
                listed.set(author, { id, content: entry.content, files });
            }
            // an empty mirror is much more likely broken than the channel being empty
            if (!listed.size && Object.keys(cache.profiles).length) return;
            const authors = [...listed.keys()];
            let changed = false;
            mirroring = true;
            const step = from => {
                try {
                    for (const author of authors.slice(from, from + MIRROR_BATCH)) {
                        const { id, content, files } = listed.get(author);
                        const current = cache.profiles[author];
                        // posted after the mirror was made
                        if (current && newest && newer(current.m, newest)) continue;
                        if (current && current.m !== id && newer(current.m, id)) {
                            forget(author);
                            changed = true;
                        }
                        if (accept(author, id, content, files)) changed = true;
                    }
                } catch (error) {
                    mirroring = false;
                    throw error;
                }
                if (from + MIRROR_BATCH < authors.length) {
                    setTimeout(() => step(from + MIRROR_BATCH), 0);
                    return;
                }
                mirroring = false;
                if (newest) {
                    for (const [author, entry] of Object.entries(cache.profiles)) {
                        if (!listed.has(author) && !newer(entry.m, newest)) {
                            forget(author);
                            changed = true;
                        }
                    }
                    if (cache.newest == null || newer(newest, cache.newest)) cache.newest = newest;
                }
                if (changed) {
                    save();
                    queueApply();
                }
            };
            step(0);
        };
        let mirrorFailed = false;
        const readMirror = () => {
            const url = trimmed(ctx.settings.mirror);
            if (!ctx.settings.showOthers || !/^https:\/\//i.test(url)) return;
            ctx.net.fetch(url)
                .then(answer => {
                    if (!answer.ok) throw new Error(`HTTP ${answer.status}`);
                    return answer.json();
                })
                .then(mirror => {
                    mirrorFailed = false;
                    applyMirror(mirror);
                })
                .catch(error => {
                    if (!mirrorFailed) ctx.log.warn(`Couldn't read the profiles mirror: ${error.message}`);
                    mirrorFailed = true;
                });
        };
        setInterval(() => syncChannel(false), MIRROR_EVERY);

        const member = () => guilds.has(PROFILES_GUILD_ID);
        ctx.gateway.on("READY", ready => {
            me = ready.user?.id ?? me;
            guilds.clear();
            for (const guild of ready.guilds ?? []) if (guild?.id) guilds.add(guild.id);
            ownPending = true;
            queueApply(false);
            setTimeout(() => remind(false), FIRST_CHECK);
            setTimeout(() => syncChannel(false), MIRROR_FIRST);
        });
        ctx.gateway.on("GUILD_CREATE", guild => guild?.id && guilds.add(guild.id));
        ctx.gateway.on("GUILD_DELETE", guild => {
            if (guild?.id && !guild.unavailable) guilds.delete(guild.id);
        });

        const notMemberWarning = () => {
            ctx.ui.toast("Only you can see this profile for now. Join the Endcord server (discord.gg/endcord) and share it again so other Endcord users see it.");
        };
        // One reminder per change. After the page's Save it always says something.
        function remind(saved) {
            const data = mine();
            const published = ctx.storage.get("published");
            const print = fingerprint(data);
            if (!data && (!published || published.f === print)) {
                if (saved) ctx.ui.toast("Saved.");
                return;
            }
            if (published?.f === print) {
                if (saved) ctx.ui.toast("Saved. Other Endcord users see it as you last shared it.");
                return;
            }
            if (!member()) {
                if (data && !ctx.storage.get("notMemberWarned")) {
                    ctx.storage.set("notMemberWarned", true);
                    notMemberWarning();
                } else if (saved) {
                    ctx.ui.toast("Saved. Only you can see it until you join the Endcord server (discord.gg/endcord) and share it.");
                }
                return;
            }
            if (!saved && ctx.storage.get("reminded") === print) return;
            ctx.storage.set("reminded", print);
            if (!data) {
                ctx.ui.toast("Profile reset. Delete your message in #profiles on the Endcord server to remove it for everyone else.");
            } else if (saved) {
                ctx.ui.toast("Saved. To show it to other Endcord users, share it again and paste it in #profiles, or type /shareprofile there.");
            } else {
                ctx.ui.toast("Your custom profile changed since you last shared it. Share it again from the Custom Profile page, or type /shareprofile in #profiles.");
            }
        }
        let remindTimer = null;
        const quiet = () => {
            if (remindTimer !== null) clearTimeout(remindTimer);
            remindTimer = null;
        };
        ctx.onSettingsChange(key => {
            ownPending = true;
            if (key === "showOthers") queueApply(true);
            else queueApply(false);
            if (key === "mirror") readMirror();
            if ((key === "showOthers" || key === "allowDiscordApi") && ctx.settings.showOthers) syncChannel(false);
            quiet();
            remindTimer = setTimeout(() => {
                remindTimer = null;
                remind(false);
            }, REMIND_AFTER);
        });
        ctx.ui.onAction("saved", () => {
            quiet();
            remind(true);
        });

        const shareMessage = () => {
            const data = mine();
            if (!data) {
                ctx.ui.toast("Nothing to share yet. Set something on the Custom Profile page first.");
                return null;
            }
            if (!sanitizeShared(data)) {
                ctx.ui.toast("Nothing here can be shared yet. Pictures have to be on cdn.discordapp.com.");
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
            quiet();
            const content = shareMessage();
            if (content === null) return;
            if (!member()) {
                ctx.ui.copy(content);
                notMemberWarning();
                return;
            }
            if (!ctx.settings.allowDiscordApi) {
                ctx.ui.copy(content);
                ctx.ui.toast("Copied your profile. Paste it in #profiles, or enable Allow Discord API for profiles before sharing automatically.");
                return;
            }
            postProfile(content)
                .then(() => ctx.ui.toast("Shared in #profiles."))
                .catch(error => {
                    ctx.ui.copy(content);
                    ctx.ui.toast(`Couldn't share automatically (${error.message}), so it was copied. Paste it in #profiles and send it.`);
                });
        });
        ctx.ui.onAction("join", () => ctx.ui.open(PROFILES_INVITE));
        ctx.ui.onAction("refresh", () => syncChannel(true));
        ctx.ui.onAction("open", () => {});
        ctx.commands.register({
            name: "shareprofile",
            description: "Share your custom profile (send it in #profiles)",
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
