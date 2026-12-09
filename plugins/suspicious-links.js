// SuspiciousLinks: Endcord's SuspiciousLinks on Phoenix. A link that only pretends to be a site like Discord or Steam
// gets a warning line under its message: look-alike names, letters from other alphabets, a brand name with bait words,
// link text naming another site, and "https://discord.com@evil.example". Everything runs on the message text alone:
// nothing is looked up online. (Endcord draws the warning as a box under the message; Phoenix draws messages itself, so
// it is a small line written under the text as the message arrives.)

const BRANDS = {
    discord: ["discord.com", "discord.gg", "discordapp.com", "discordapp.net", "discord.media", "discord.new", "discord.gift", "discord.gifts", "discord.dev", "discord.co", "discordstatus.com", "discord.store", "discordmerch.com", "dis.gd"],
    discordapp: ["discordapp.com", "discordapp.net"],
    steamcommunity: ["steamcommunity.com"],
    steampowered: ["steampowered.com"],
    steam: ["steampowered.com", "steamcommunity.com", "steamstatic.com", "steamgames.com", "steamdeck.com", "s.team"],
    paypal: ["paypal.com", "paypal.me"],
    roblox: ["roblox.com"],
    epicgames: ["epicgames.com"],
    github: ["github.com", "github.io", "githubusercontent.com"],
    twitch: ["twitch.tv"],
    youtube: ["youtube.com", "youtu.be"],
    instagram: ["instagram.com"],
    spotify: ["spotify.com"],
    netflix: ["netflix.com"],
    coinbase: ["coinbase.com"],
    binance: ["binance.com"],
    metamask: ["metamask.io"],
    opensea: ["opensea.io"],
    microsoft: ["microsoft.com", "live.com", "microsoftonline.com"],
    riotgames: ["riotgames.com"],
    minecraft: ["minecraft.net"],
    playstation: ["playstation.com"]
};
const OFFICIAL = new Set(Object.values(BRANDS).flat());
const BAIT = /nitro|gift|free|airdrop|giveaway|claim|promo|reward|verif|login|signin|auth|support|appeal|secur|bonus|drop/;
// Well known sites that have a name and one of those words in them, and are what they say they are
const KNOWN_SITES = new Set(["steamgifts.com", "steamtrades.com"]);
// Two-part endings, so "evil.co.uk" counts as one site rather than as "co.uk"
const SECOND_LEVEL = new Set(["co.uk", "org.uk", "ac.uk", "com.br", "com.tr", "com.au", "net.au", "co.jp", "co.kr", "com.mx", "com.ar", "co.in", "com.cn", "com.ru", "co.nz", "com.pl", "co.za"]);

function siteOf(host) {
    const labels = host.replace(/\.$/, "").split(".");
    const take = labels.length > 2 && SECOND_LEVEL.has(labels.slice(-2).join(".")) ? 3 : 2;
    return labels.slice(-take).join(".");
}

// Cyrillic and Greek letters that look like Latin ones, from their code points
const CONFUSABLE = Object.fromEntries(
    [
        [0x430, "a"], [0x435, "e"], [0x43e, "o"], [0x440, "p"], [0x441, "c"], [0x443, "y"], [0x445, "x"], [0x456, "i"], [0x458, "j"],
        [0x501, "d"], [0x4bb, "h"], [0x4cf, "l"], [0x455, "s"], [0x51b, "q"], [0x51d, "w"], [0x43a, "k"], [0x43c, "m"], [0x442, "t"],
        [0x432, "b"], [0x43d, "h"], [0x3bf, "o"], [0x3b1, "a"], [0x3bd, "v"], [0x3c1, "p"], [0x3c4, "t"], [0x3b9, "i"], [0x3ba, "k"],
        [0x3c7, "x"], [0x3c5, "u"], [0x3b5, "e"], [0x269, "i"], [0x131, "i"], [0x261, "g"], [0x2113, "l"]
    ].map(([code, latin]) => [String.fromCodePoint(code), latin])
);

function readAs(label) {
    return [...label.toLowerCase()]
        .map(c => CONFUSABLE[c] ?? c)
        .join("")
        .replace(/-/g, "")
        .replace(/rn/g, "m").replace(/vv/g, "w").replace(/cl/g, "d")
        .replace(/[1l|!]/g, "i").replace(/0/g, "o").replace(/3/g, "e").replace(/4/g, "a").replace(/5/g, "s").replace(/7/g, "t").replace(/\$/g, "s");
}

function distance(a, b) {
    if (Math.abs(a.length - b.length) > 2) return 3;
    let prev = Array.from({ length: b.length + 1 }, (_, i) => i);
    for (let i = 1; i <= a.length; i++) {
        const row = [i];
        for (let j = 1; j <= b.length; j++) row[j] = Math.min(prev[j] + 1, row[j - 1] + 1, prev[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
        prev = row;
    }
    return prev[b.length];
}

function decodePunycode(input) {
    const BASE = 36, T_MIN = 1, T_MAX = 26;
    const adapt = (delta, points, first) => {
        delta = first ? Math.floor(delta / 700) : delta >> 1;
        delta += Math.floor(delta / points);
        let k = 0;
        for (; delta > ((BASE - T_MIN) * T_MAX) >> 1; k += BASE) delta = Math.floor(delta / (BASE - T_MIN));
        return k + Math.floor(((BASE - T_MIN + 1) * delta) / (delta + 38));
    };
    const digitOf = c => (c >= 48 && c <= 57 ? c - 22 : c >= 97 && c <= 122 ? c - 97 : c >= 65 && c <= 90 ? c - 65 : BASE);
    const dash = input.lastIndexOf("-");
    const out = dash > 0 ? [...input.slice(0, dash)].map(c => c.codePointAt(0)) : [];
    let n = 128, i = 0, bias = 72, pos = dash > 0 ? dash + 1 : 0;
    while (pos < input.length) {
        const old = i;
        for (let w = 1, k = BASE; ; k += BASE) {
            if (pos >= input.length) return null;
            const digit = digitOf(input.charCodeAt(pos++));
            if (digit >= BASE) return null;
            i += digit * w;
            const tt = k <= bias ? T_MIN : k >= bias + T_MAX ? T_MAX : k - bias;
            if (digit < tt) break;
            w *= BASE - tt;
        }
        bias = adapt(i - old, out.length + 1, old === 0);
        n += Math.floor(i / (out.length + 1));
        i %= out.length + 1;
        if (n > 0x10ffff) return null;
        out.splice(i++, 0, n);
    }
    return String.fromCodePoint(...out);
}

const isOfficial = host => OFFICIAL.has(siteOf(host));
const OTHER_ALPHABETS = /[Ͱ-ϿЀ-ӿ]/;

function checkHost(host) {
    if (isOfficial(host)) return null;
    const site = siteOf(host);
    // "discord.com.evil.example": the real name in front of someone else's site
    for (const real of OFFICIAL) {
        if (host.startsWith(`${real}.`) || host.includes(`.${real}.`)) return { kind: "lookalike", host, real };
    }
    const label = site.split(".")[0];
    const shown = label.startsWith("xn--") ? decodePunycode(label.slice(4)) : label;
    if (shown == null) return null;
    const mixes = /[a-z]/i.test(shown) && OTHER_ALPHABETS.test(shown);
    const read = readAs(shown);
    for (const [brand, domains] of Object.entries(BRANDS)) {
        const target = readAs(brand);
        // A typo of the name, keeping its first letter: "finance" isn't a misspelled "binance"
        const close = read === target || (target.length >= 6 && read[0] === target[0] && distance(read, target) <= (target.length >= 10 ? 2 : 1));
        // The real name with a different ending, like discord.ru, is often someone's fan site: only near misses count
        if (close && shown !== brand) return { kind: shown !== label || mixes ? "alphabets" : "lookalike", host, real: domains[0] };
        if (read.includes(target) && read !== target && BAIT.test(read) && !KNOWN_SITES.has(site)) return { kind: "bait", host, real: domains[0] };
    }
    if (mixes) return { kind: "alphabets", host };
    return null;
}

const LINK_RE = /\[([^\]\n]{1,200})\]\(\s*<?(https?:\/\/[^\s)>]+)>?\s*\)|(https?:\/\/[^\s<>()[\]]+)/g;
const DOMAIN_TEXT = /^(?:https?:\/\/)?((?:[\w-]+\.)+[a-z]{2,})(?:[/:?#]|$)/i;

function checkMessage(content) {
    const warnings = [];
    const seen = new Set();
    let count = 0;
    for (const m of content.matchAll(LINK_RE)) {
        if (++count > 20 || warnings.length >= 2) break;
        const raw = m[2] ?? m[3];
        let url;
        try {
            url = new URL(raw);
        } catch {
            continue;
        }
        const host = url.hostname.toLowerCase();
        if (seen.has(host)) continue;
        seen.add(host);
        // "https://discord.com@evil.example" goes to evil.example
        if (url.username || url.password) {
            const shown = raw.replace(/^https?:\/\//, "").split("@")[0];
            warnings.push({ kind: "userinfo", host, shown });
            continue;
        }
        const found = checkHost(host);
        if (found) {
            warnings.push(found);
            continue;
        }
        // [discord.com](https://evil.example): the text names a site the link doesn't go to
        const text = m[1]?.trim();
        const named = text && DOMAIN_TEXT.exec(text)?.[1]?.toLowerCase();
        if (named && siteOf(named) !== siteOf(host)) warnings.push({ kind: "hidden", host, shown: named });
    }
    return warnings;
}

function describe(w) {
    switch (w.kind) {
        case "lookalike":
            return `${w.host} looks like ${w.real}, but it's a different site.`;
        case "bait":
            return `${w.host} uses the name of ${w.real}, but it isn't ${w.real}.`;
        case "alphabets":
            return w.real ? `${w.host} is spelled with letters from another alphabet to look like ${w.real}.` : `${w.host} mixes letters from different alphabets, a common way to fake a site's name.`;
        case "hidden":
            return `The link says ${w.shown} but goes to ${w.host}.`;
        case "userinfo":
            return `The link starts with ${w.shown} but goes to ${w.host}.`;
    }
}

export default definePlugin({
    name: "SuspiciousLinks",
    description: "Warns you under a message when a link in it only pretends to be a site like Discord or Steam: look-alike names, letters from other alphabets and links that hide where they go. Nothing is looked up online.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["Privacy", "Chat"],
    start(ctx) {
        const cache = new Map();
        const warn = message => {
            const { content } = message;
            if (typeof content !== "string" || !content.includes("http")) return;
            // Not your own: Discord puts a message's text in the edit box, and an edit would save the warning into it
            if (message.author?.id && message.author.id === ctx.discord.me()?.id) return;
            let warnings = cache.get(content);
            if (!warnings) {
                warnings = checkMessage(content);
                if (cache.size > 500) cache.clear();
                cache.set(content, warnings);
            }
            if (!warnings.length) return;
            return { ...message, content: `${content}\n${warnings.map(w => `-# Suspicious link: ${describe(w)}`).join("\n")}` };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", warn);
        ctx.gateway.intercept("MESSAGE_UPDATE", warn);
    }
});
