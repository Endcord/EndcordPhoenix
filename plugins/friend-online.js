// Friend Online: a notification when a friend comes online, goes idle, or starts Do Not Disturb. It reads the presence
// updates Discord already sends, and only tracks people on your friends list.

export default definePlugin({
    name: "Friend Online",
    description: "Tells you when a friend comes online, goes idle, or switches to Do Not Disturb.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "social",
    tags: ["popular"],
    settings: {
        online: { type: "boolean", default: true, description: "Notify when a friend comes online" },
        idle: { type: "boolean", default: false, description: "Notify when a friend goes idle" },
        dnd: { type: "boolean", default: false, description: "Notify when a friend switches to Do Not Disturb" },
        offline: { type: "boolean", default: false, description: "Notify when a friend goes offline" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many presence changes to keep" }
    },
    start(ctx) {
        const friends = new Set();
        const names = new Map();
        const statuses = new Map();
        const interesting = status => {
            if (status === "online") return ctx.settings.online;
            if (status === "idle") return ctx.settings.idle;
            if (status === "dnd") return ctx.settings.dnd;
            if (status === "offline") return ctx.settings.offline;
            return false;
        };
        ctx.gateway.on("READY", ready => {
            friends.clear();
            for (const relation of ready.relationships ?? []) {
                if (Number(relation.type) === 1 && relation.user?.id) {
                    friends.add(relation.user.id);
                    names.set(relation.user.id, relation.user.global_name || relation.user.username || relation.user.id);
                }
            }
            statuses.clear();
        });
        ctx.gateway.on("RELATIONSHIP_ADD", relation => {
            if (Number(relation.type) !== 1 || !relation.user?.id) return;
            friends.add(relation.user.id);
            names.set(relation.user.id, relation.user.global_name || relation.user.username || relation.user.id);
        });
        ctx.gateway.on("RELATIONSHIP_REMOVE", relation => {
            const id = relation.user?.id ?? relation.id;
            friends.delete(id);
            names.delete(id);
            statuses.delete(id);
        });
        ctx.gateway.on("PRESENCE_UPDATE", presence => {
            const id = presence.user?.id;
            if (!id || !friends.has(id)) return;
            const status = presence.status ?? "offline";
            const before = statuses.get(id);
            statuses.set(id, status);
            if (before === status || !interesting(status)) return;
            const name = presence.user.global_name || presence.user.username || names.get(id) || id;
            const label = { online: "is online", idle: "went idle", dnd: "is on Do Not Disturb", offline: "went offline" }[status] ?? status;
            ctx.ui.toast(`${name} ${label}`);
            const list = ctx.storage.get("presence") ?? [];
            list.push({ userId: id, username: name, status, at: new Date().toISOString() });
            ctx.storage.set("presence", list.slice(-ctx.settings.history));
        });
    }
});
