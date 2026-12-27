export default definePlugin({
    apiVersion: 2,
    name: "NoProfileThemes",
    description: "Completely removes Nitro profile themes from everyone but yourself",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "appearance",
    tags: ["Appearance"],
    permissions: ["requests"],
    // one strips others' themes, the other shows the ones hidden in their bios
    conflicts: ["fake-profile-themes"],
    // profiles Discord already loaded keep their theme until a restart
    restartNeeded: true,
    start(ctx) {
        ctx.http.onResponse({ method: "GET", path: "/users/:id/profile" }, response => {
            const body = response.body;
            if (!body?.user?.id || body.user.id === ctx.discord.me()?.id) return;
            const plain = profile => (profile && profile.theme_colors ? { ...profile, theme_colors: null } : profile);
            if (!body.user_profile?.theme_colors && !body.guild_member_profile?.theme_colors) return;
            return { body: { ...body, user_profile: plain(body.user_profile), guild_member_profile: plain(body.guild_member_profile) } };
        });
    }
});
