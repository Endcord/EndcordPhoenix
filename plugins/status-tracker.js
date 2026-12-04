// Status Tracker: custom statuses are the small text under someone's name. This remembers what a friend's status said and
// notifies when it changes, so a "brb" or "in a meeting" is not missed.

export default definePlugin({
    name: "Status Tracker",
    description: "Remembers friends' custom statuses and tells you when one changes.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "social",
    tags: [],
    settings: {
        friendsOnly: { type: "boolean", default: true, description: "Only track people on your friends list" },
        toast: { type: "boolean", default: true, description: "Notify when a custom status changes" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many status changes to keep" }
    },
    start(ctx) {
        const friends = new Set();
        const last = new Map();
        const custom = presence => (presence.activities ?? []).find(activity => activity.type === 4);
        const textOf = activity => {
            if (!activity) return "";
            const emoji = activity.emoji ? `${activity.emoji.name ?? ""} ` : "";
            return `${emoji}${activity.state ?? ""}`.trim();
        };
        ctx.gateway.on("READY", ready => {
            friends.clear();
            for (const relation of ready.relationships ?? []) if (Number(relation.type) === 1 && relation.user?.id) friends.add(relation.user.id);
            last.clear();
        });
        ctx.gateway.on("RELATIONSHIP_ADD", relation => {
            if (Number(relation.type) === 1 && relation.user?.id) friends.add(relation.user.id);
        });
        ctx.gateway.on("PRESENCE_UPDATE", presence => {
            const id = presence.user?.id;
            if (!id) return;
            if (ctx.settings.friendsOnly && !friends.has(id)) return;
            const text = textOf(custom(presence));
            const before = last.get(id);
            last.set(id, text);
            if (before === text) return;
            if (before !== undefined && ctx.settings.toast) {
                const name = presence.user.global_name || presence.user.username || id;
                ctx.ui.toast(text ? `${name} is now “${text}”` : `${name} cleared their custom status`);
            }
            if (before === undefined && !text) return;
            const list = ctx.storage.get("statuses") ?? [];
            list.push({ userId: id, username: presence.user.global_name || presence.user.username || id, status: text, at: new Date().toISOString() });
            ctx.storage.set("statuses", list.slice(-ctx.settings.history));
        });
    }
});
