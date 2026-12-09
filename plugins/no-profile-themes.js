// NoProfileThemes: Endcord's NoProfileThemes on Phoenix. Other people's profiles open without their Nitro theme
// colours; yours keeps its own.

export default definePlugin({
    name: "NoProfileThemes",
    description: "Completely removes Nitro profile themes from everyone but yourself",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "appearance",
    tags: ["Appearance"],
    // What it changes comes with users and profiles as Discord loads them: ones already loaded change after a restart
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
