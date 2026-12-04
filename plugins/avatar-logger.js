// Avatar Logger: when someone changes their avatar, the new one looks familiar and the old one is gone. This keeps the
// previous hash so the gallery can still show it.

export default definePlugin({
    name: "Avatar Logger",
    description: "Notifies you when someone changes their avatar and keeps the previous avatars in a small gallery.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "social",
    tags: [],
    settings: {
        toast: { type: "boolean", default: true, description: "Notify when an avatar changes" },
        keep: { type: "number", default: 5, min: 1, max: 20, description: "How many old avatars to keep per person" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many avatar changes to keep" }
    },
    start(ctx) {
        const avatars = new Map();
        const remember = user => {
            if (!user?.id) return;
            avatars.set(user.id, { username: user.global_name || user.username || user.id, hash: user.avatar ?? null });
        };
        ctx.gateway.on("READY", ready => remember(ready.user));
        ctx.gateway.on("MESSAGE_CREATE", message => remember(message.author));
        ctx.gateway.on("USER_UPDATE", user => {
            const before = avatars.get(user.id);
            remember(user);
            if (!before || before.hash === (user.avatar ?? null)) return;
            const name = user.global_name || user.username || user.id;
            if (ctx.settings.toast) ctx.ui.toast(`${name} changed their avatar`);
            const history = ctx.storage.get("changes") ?? [];
            history.push({ userId: user.id, username: name, before: before.hash, after: user.avatar ?? null, at: new Date().toISOString() });
            ctx.storage.set("changes", history.slice(-ctx.settings.history));
            const gallery = ctx.storage.get("gallery") ?? {};
            const entry = gallery[user.id] ?? { username: name, avatars: [] };
            entry.username = name;
            if (before.hash) entry.avatars.push({ hash: before.hash, seenAt: new Date().toISOString() });
            entry.avatars = entry.avatars.slice(-ctx.settings.keep);
            gallery[user.id] = entry;
            ctx.storage.set("gallery", gallery);
        });
    }
});
