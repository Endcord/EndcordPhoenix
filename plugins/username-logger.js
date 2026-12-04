// Username Logger: Discord lets people change their username and display name. This keeps a small history from the user
// updates the client receives, so an unfamiliar name has a paper trail.

export default definePlugin({
    name: "Username Logger",
    description: "Notifies you when someone changes their username or display name, and keeps the old one.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "social",
    tags: [],
    settings: {
        toast: { type: "boolean", default: true, description: "Notify when a name changes" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many name changes to keep" }
    },
    start(ctx) {
        const users = new Map();
        const remember = user => {
            if (!user?.id) return;
            users.set(user.id, { username: user.username ?? "", globalName: user.global_name ?? null });
            while (users.size > 5000) users.delete(users.keys().next().value);
        };
        ctx.gateway.on("READY", ready => {
            if (ready.user) remember(ready.user);
        });
        ctx.gateway.on("MESSAGE_CREATE", message => remember(message.author));
        ctx.gateway.on("USER_UPDATE", user => {
            const before = users.get(user.id);
            const next = { username: user.username ?? "", globalName: user.global_name ?? null };
            users.set(user.id, next);
            if (!before) return;
            const changes = [];
            if (before.username !== next.username) changes.push({ field: "username", from: before.username, to: next.username });
            if (before.globalName !== next.globalName) changes.push({ field: "display name", from: before.globalName, to: next.globalName });
            if (!changes.length) return;
            const name = next.globalName || next.username || user.id;
            if (ctx.settings.toast) {
                const what = changes.map(change => `${change.field} “${change.from || "(none)"}” → “${change.to || "(none)"}”`).join(", ");
                ctx.ui.toast(`${name}: ${what}`);
            }
            const list = ctx.storage.get("changes") ?? [];
            list.push({ userId: user.id, name, changes, at: new Date().toISOString() });
            ctx.storage.set("changes", list.slice(-ctx.settings.history));
        });
    }
});
