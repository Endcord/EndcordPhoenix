// Relationship Notifier: friend requests, new friends, and blocks are easy to miss in the friends tab. This notices the
// relationship events as they arrive and keeps a short history.

const TYPES = { 1: "friend", 2: "blocked", 3: "incoming request", 4: "outgoing request" };

export default definePlugin({
    name: "Relationship Notifier",
    description: "Notifies you about friend requests, new friends, removed friends, and blocks.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "social",
    tags: ["popular"],
    settings: {
        requests: { type: "boolean", default: true, description: "Notify about incoming friend requests" },
        friends: { type: "boolean", default: true, description: "Notify when a friend is added or removed" },
        blocks: { type: "boolean", default: false, description: "Notify when someone is blocked or unblocked" },
        history: { type: "number", default: 100, min: 10, max: 500, description: "How many relationship changes to keep" }
    },
    start(ctx) {
        const known = new Map();
        const add = (relation, kind, how) => {
            const user = relation.user ?? {};
            const name = user.global_name || user.username || user.id || "someone";
            const type = Number(relation.type);
            if (type === 3 && !ctx.settings.requests) return;
            if (type === 1 && !ctx.settings.friends) return;
            if (type === 2 && !ctx.settings.blocks) return;
            ctx.ui.toast(`${name}: ${kind}`);
            const list = ctx.storage.get("changes") ?? [];
            list.push({ userId: user.id ?? relation.id ?? null, username: name, type: TYPES[type] ?? String(type), kind, how, at: new Date().toISOString() });
            ctx.storage.set("changes", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("READY", ready => {
            known.clear();
            for (const relation of ready.relationships ?? []) known.set(String(relation.id ?? relation.user?.id), Number(relation.type));
        });
        ctx.gateway.on("RELATIONSHIP_ADD", relation => {
            const id = String(relation.id ?? relation.user?.id);
            const type = Number(relation.type);
            if (!known.has(id)) {
                if (type === 3) add(relation, "sent you a friend request", "request");
                else if (type === 4) add(relation, "has a pending request from you", "request");
                else if (type === 1) add(relation, "is now your friend", "added");
                else if (type === 2) add(relation, "was blocked", "blocked");
            } else if (known.get(id) !== type) {
                add(relation, `is now ${TYPES[type] ?? type}`, "changed");
            }
            known.set(id, type);
        });
        ctx.gateway.on("RELATIONSHIP_REMOVE", relation => {
            const id = String(relation.id ?? relation.user?.id);
            const was = known.get(id);
            known.delete(id);
            if (relation.user) add(relation, was === 1 ? "is no longer your friend" : "was removed from your relationships", "removed");
        });
        ctx.gateway.on("RELATIONSHIP_UPDATE", relation => {
            const id = String(relation.id ?? relation.user?.id);
            const before = known.get(id);
            const type = Number(relation.type);
            if (before !== undefined && before !== type) add(relation, `is now ${TYPES[type] ?? type}`, "changed");
            known.set(id, type);
        });
    }
});
