// FakeProfileThemes: Endcord's FakeProfileThemes on Phoenix. Profile theme colours hidden in a bio as invisible "3y3"
// text show as that profile's theme, as they do for everyone with the plugin. To set yours: put your two colours below,
// press "Copy 3y3", and paste the invisible text anywhere in your bio. (Endcord has colour pickers and a preview; here the
// colours are typed as #rrggbb.)

function encode(primary, accent) {
    const message = `[#${primary.toString(16).padStart(6, "0")},#${accent.toString(16).padStart(6, "0")}]`;
    const encoded = Array.from(message)
        .map(x => x.codePointAt(0))
        .filter(x => x >= 0x20 && x <= 0x7f)
        .map(x => String.fromCodePoint(x + 0xe0000))
        .join("");
    return ` ${encoded}`;
}

// The hidden "[#rrggbb,#rrggbb]", each character moved up to the tag block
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
    name: "FakeProfileThemes",
    description: "Allows profile theming by hiding the colors in your bio thanks to invisible 3y3 encoding",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "appearance",
    tags: ["Appearance", "Customisation"],
    // What it changes comes with users and profiles as Discord loads them: ones already loaded change after a restart
    restartNeeded: true,
    settings: {
        nitroFirst: {
            type: "select",
            default: true,
            description: "Default color source if both are present",
            options: [{ label: "Nitro colors", value: true }, { label: "Fake colors", value: false }]
        },
        primary: { type: "string", default: "#000000", description: "Primary colour, for Copy 3y3" },
        accent: { type: "string", default: "#000000", description: "Accent colour, for Copy 3y3" }
    },
    actions: {
        copy: { label: "Copy 3y3", description: "Copy your colours as invisible text to paste in your bio" }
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
                ctx.ui.toast("Write both colours as #rrggbb first.");
                return;
            }
            ctx.ui.copy(encode(primary, accent));
            ctx.ui.toast("Copied: paste it anywhere in your bio.");
        });
    }
});
