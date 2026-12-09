// Badges from the GlobalBadges API go before Discord's own on a profile. The list is fetched at start and every 30 minutes.

const serviceMap = {
    badgevault: "BadgeVault",
    nekocord: "Nekocord",
    reviewdb: "ReviewDB",
    aero: "Aero",
    aliucord: "Aliucord",
    raincord: "Raincord",
    velocity: "Velocity",
    enmity: "Enmity",
    paicord: "Paicord"
};
const blockedMods = ["vencord", "endcord"];
const REFRESH_MS = 1000 * 60 * 30;

export default definePlugin({
    name: "GlobalBadges",
    description: "Adds global badges from other client mods",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "appearance",
    tags: ["Appearance"],
    permissions: ["requests", "net", "users"],
    // Users and profiles Discord has already loaded only change after a restart
    restartNeeded: true,
    settings: {
        showPrefix: { type: "boolean", default: true, description: "Show the mod's name before the badge name" },
        showSuffix: { type: "boolean", default: false, description: "Show the mod's name after the badge name" },
        showCustom: { type: "boolean", default: true, description: "Show custom badges" },
        showNekocord: { type: "boolean", default: true, description: "Show Nekocord badges" },
        showReviewDB: { type: "boolean", default: true, description: "Show ReviewDB badges" },
        showAero: { type: "boolean", default: true, description: "Show Aero badges" },
        showAliucord: { type: "boolean", default: true, description: "Show Aliucord badges" },
        showRaincord: { type: "boolean", default: true, description: "Show Raincord badges" },
        showVelocity: { type: "boolean", default: true, description: "Show Velocity badges" },
        showEnmity: { type: "boolean", default: true, description: "Show Enmity badges" },
        showPaicord: { type: "boolean", default: true, description: "Show Paicord badges" },
        apiUrl: { type: "string", default: "https://badges.equicord.org/", description: "Badge API URL" }
    },
    actions: {
        refetch: { label: "Refetch", description: "Fetch the badge list again" }
    },
    start(ctx) {
        // user id -> badges, as the API lists them
        let users = {};

        const loadBadges = () => {
            const base = ctx.settings.apiUrl || "https://badges.equicord.org/";
            const url = base.endsWith("/") ? `${base}users` : `${base}/users`;
            return ctx.net
                .fetch(url, { headers: { "Cache-Control": "no-cache" } })
                .then(response => (response.ok ? response.json() : Promise.reject(new Error(`status ${response.status}`))))
                .then(data => {
                    users = data && typeof data.users === "object" && data.users ? data.users : {};
                });
        };

        const badgesOf = userId => {
            const s = ctx.settings;
            const conditionalMods = {
                aero: s.showAero, velocity: s.showVelocity, badgevault: s.showCustom, nekocord: s.showNekocord, reviewdb: s.showReviewDB,
                aliucord: s.showAliucord, raincord: s.showRaincord, enmity: s.showEnmity, paicord: s.showPaicord
            };
            const listed = Array.isArray(users[userId]) ? users[userId] : [];
            return listed
                .filter(b => b && typeof b.mod === "string" && !blockedMods.includes(b.mod) && !(b.mod in conditionalMods && !conditionalMods[b.mod]))
                .map(b => {
                    const modFormatted = serviceMap[b.mod] ?? b.mod;
                    // Prefix wins when both are on, since Endcord turns one off when the other goes on
                    const prefix = s.showPrefix ? `${modFormatted} - ` : "";
                    const suffix = s.showSuffix && !s.showPrefix ? ` - ${modFormatted}` : "";
                    return { ...b, key: b.tooltip, tooltip: prefix + String(b.tooltip ?? "") + suffix };
                });
        };

        ctx.http.onResponse({ method: "GET", path: "/users/:id/profile" }, response => {
            const body = response.body;
            const userId = body?.user?.id;
            if (!userId) return;
            const badges = badgesOf(userId).flatMap((badge, idx) => {
                const icon = typeof badge.badge === "string" ? ctx.ui.image(badge.badge) : null;
                return icon ? [{ id: `global_badges_badge_${idx}`, description: badge.tooltip, icon }] : [];
            });
            if (!badges.length) return;
            return { body: { ...body, badges: [...badges, ...(body.badges ?? [])] } };
        });

        loadBadges().catch(error => ctx.log.warn(`Couldn't fetch the global badges: ${error.message}`));
        setInterval(() => loadBadges().catch(error => ctx.log.warn(`Couldn't fetch the global badges: ${error.message}`)), REFRESH_MS);
        ctx.ui.onAction("refetch", () => {
            loadBadges()
                .then(() => ctx.ui.toast("Global badges refetched"))
                .catch(error => ctx.ui.toast(`Couldn't refetch the global badges: ${error.message}`));
        });
    }
});
