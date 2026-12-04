// Session Summary: says hello with what this session actually loaded, instead of making you guess whether the client
// connected. It also notes reconnects, which is when a stale session shows up as a gap.

export default definePlugin({
    name: "Session Summary",
    description: "Shows the signed-in account, server and DM counts when Discord connects, and notes reconnects.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "utility",
    tags: [],
    settings: {
        toast: { type: "boolean", default: true, description: "Show a notification when the session is ready" },
        reconnects: { type: "boolean", default: true, description: "Note RESUMED frames, which mean the session reconnected" }
    },
    start(ctx) {
        const show = text => {
            if (ctx.settings.toast) ctx.ui.toast(text);
            ctx.log.info(text);
        };
        ctx.gateway.on("READY", ready => {
            const user = ready.user ?? ctx.discord.me() ?? {};
            const name = user.global_name || user.username || "you";
            const guilds = Array.isArray(ready.guilds) ? ready.guilds.filter(guild => !guild.unavailable).length : 0;
            const dms = Array.isArray(ready.private_channels) ? ready.private_channels.length : 0;
            const friends = Array.isArray(ready.relationships) ? ready.relationships.filter(rel => rel.type === 1).length : 0;
            ctx.storage.set("session", {
                user: { id: user.id ?? null, username: user.username ?? null, globalName: user.global_name ?? null },
                guilds,
                dms,
                friends,
                at: new Date().toISOString()
            });
            show(`Signed in as ${name} · ${guilds} servers · ${dms} DMs · ${friends} friends`);
        });
        ctx.gateway.on("RESUMED", () => {
            if (!ctx.settings.reconnects) return;
            ctx.storage.set("resumedAt", new Date().toISOString());
            ctx.log.info("session resumed after a reconnect");
        });
    }
});
