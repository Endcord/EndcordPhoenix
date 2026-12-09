// GlobalBadges: Endcord's GlobalBadges on Phoenix. The badges other client mods give their users (Aero, Aliucord,
// Enmity, Nekocord, ReviewDB, Velocity and more, from the GlobalBadges API) show on those people's profiles, before
// Discord's own, with the mod's name in front or behind as you choose. The list is fetched when the plugin starts and
// every 30 minutes; "Refetch" gets it now. Each badge's picture is loaded from the address the API gives (ui.image).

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
    // What it changes comes with users and profiles as Discord loads them: ones already loaded change after a restart
    restartNeeded: true,
    settings: {
        showPrefix: { type: "boolean", default: true, description: "Shows the Mod as Prefix" },
        showSuffix: { type: "boolean", default: false, description: "Shows the Mod as Suffix" },
        showCustom: { type: "boolean", default: true, description: "Show Custom Badges" },
        showNekocord: { type: "boolean", default: true, description: "Show Nekocord Badges" },
        showReviewDB: { type: "boolean", default: true, description: "Show ReviewDB Badges" },
        showAero: { type: "boolean", default: true, description: "Show Aero Badges" },
        showAliucord: { type: "boolean", default: true, description: "Show Aliucord Badges" },
        showRaincord: { type: "boolean", default: true, description: "Show Raincord Badges" },
        showVelocity: { type: "boolean", default: true, description: "Show Velocity Badges" },
        showEnmity: { type: "boolean", default: true, description: "Show Enmity Badges" },
        showPaicord: { type: "boolean", default: true, description: "Show Paicord Badges" },
        apiUrl: { type: "string", default: "https://badges.equicord.org/", description: "API to use" }
    },
    actions: {
        refetch: { label: "Refetch", description: "Refetch Global Badges" }
    },
    start(ctx) {
        // user id -> the badges the API lists, as it lists them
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

        // A user's badges, filtered and named as the settings ask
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
                    // One of the two: the prefix wins, as switching one on turns the other off in Endcord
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
                .then(() => ctx.ui.toast("Successfully refetched global badges!"))
                .catch(error => ctx.ui.toast(`Couldn't refetch the global badges: ${error.message}`));
        });
    }
});
