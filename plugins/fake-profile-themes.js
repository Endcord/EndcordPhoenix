// Theme colours hidden in a bio as invisible "3y3" text show as that profile's theme. Endcord's colour pickers and
// preview aren't ported, so the colours are typed.

function encode(primary, accent) {
    const message = `[#${primary.toString(16).padStart(6, "0")},#${accent.toString(16).padStart(6, "0")}]`;
    const encoded = Array.from(message)
        .map(x => x.codePointAt(0))
        .filter(x => x >= 0x20 && x <= 0x7f)
        .map(x => String.fromCodePoint(x + 0xe0000))
        .join("");
    return ` ${encoded}`;
}

// "[#rrggbb,#rrggbb]" shifted into the Unicode tag block (U+E0000)
const HIDDEN = (() => {
    const tag = code => String.fromCodePoint(0xe0000 + code);
    const hex = `[${tag(0x61)}-${tag(0x66)}${tag(0x41)}-${tag(0x46)}${tag(0x30)}-${tag(0x39)}]{1,6}`;
    return new RegExp(`${tag(0x5b)}${tag(0x23)}(${hex})${tag(0x2c)}${tag(0x23)}(${hex})${tag(0x5d)}`, "u");
})();

function decode(bio) {
    if (bio == null) return null;
    const colorString = bio.match(HIDDEN);
    if (colorString == null) return null;
    const parsed = [...colorString[0]].map(x => String.fromCodePoint(x.codePointAt(0) - 0xe0000)).join("");
    return parsed
        .substring(1, parsed.length - 1)
        .split(",")
        .map(x => parseInt(x.replace("#", "0x"), 16));
}

const colour = text => {
    const match = /^#?([0-9a-f]{6})$/i.exec(String(text).trim());
    return match ? parseInt(match[1], 16) : null;
};

export default definePlugin({
    apiVersion: 2,
    name: "FakeProfileThemes",
    description: "Profile theme colors without Nitro, hidden in your bio as invisible text",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "appearance",
    tags: ["Appearance", "Customization"],
    permissions: ["requests", "clipboard", "ui-actions"],
    // Users and profiles Discord has already loaded only change after a restart
    restartNeeded: true,
    settings: {
        nitroFirst: {
            type: "select",
            default: true,
            description: "Colors to show when a profile has both",
            options: [{ label: "Nitro colors", value: true }, { label: "Fake colors", value: false }]
        },
        primary: { type: "string", default: "#000000", description: "Primary color for Copy 3y3, as #rrggbb" },
        accent: { type: "string", default: "#000000", description: "Accent color for Copy 3y3, as #rrggbb" }
    },
    actions: {
        copy: { label: "Copy 3y3", description: "Copy your colors as invisible text to paste anywhere in your bio" }
    },
    start(ctx) {
        ctx.http.onResponse({ method: "GET", path: "/users/:id/profile" }, response => {
            const body = response.body;
            const profile = body?.user_profile;
            const bio = profile?.bio ?? body?.user?.bio;
            if (!bio) return;
            if (ctx.settings.nitroFirst && profile?.theme_colors) return;
            const colors = decode(bio);
            if (!colors) return;
            return { body: { ...body, premium_type: body.premium_type || 2, user_profile: { ...(profile ?? {}), theme_colors: colors } } };
        });
        ctx.ui.onAction("copy", () => {
            const primary = colour(ctx.settings.primary);
            const accent = colour(ctx.settings.accent);
            if (primary === null || accent === null) {
                ctx.ui.toast("Write both colors as #rrggbb first.");
                return;
            }
            ctx.ui.copy(encode(primary, accent));
            ctx.ui.toast("Copied. Paste it anywhere in your bio.");
        });
    }
});
