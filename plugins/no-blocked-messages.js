// New messages are dropped before Discord sees them, so there's no line, unread mark or ping. History loaded later is
// drawn by Phoenix and still shows its collapsed "blocked message" line.

export default definePlugin({
    apiVersion: 2,
    name: "NoBlockedMessages",
    description: "Hides all blocked/ignored messages from chat completely",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "filters",
    tags: ["Accessibility", "Chat"],
    permissions: ["gateway-read", "gateway-write"],
    settings: {
        applyToIgnoredUsers: { type: "boolean", default: true, description: "Also hide messages from ignored users" }
    },
    start(ctx) {
        // user id -> { type, ignored }
        const relationships = new Map();
        const learn = relationship => {
            const id = String(relationship.id ?? relationship.user_id ?? relationship.user?.id);
            relationships.set(id, { type: Number(relationship.type), ignored: Boolean(relationship.user_ignored) });
        };
        ctx.gateway.on("READY", ready => {
            relationships.clear();
            (ready.relationships ?? []).forEach(learn);
        });
        ctx.gateway.on("RELATIONSHIP_ADD", learn);
        ctx.gateway.on("RELATIONSHIP_UPDATE", learn);
        ctx.gateway.on("RELATIONSHIP_REMOVE", relationship => relationships.delete(String(relationship.id)));

        const hidden = authorId => {
            const relation = relationships.get(String(authorId));
            if (!relation) return false;
            return relation.type === 2 || (ctx.settings.applyToIgnoredUsers && relation.ignored);
        };
        ctx.gateway.intercept("MESSAGE_CREATE", message => (hidden(message.author?.id) ? null : undefined));
    }
});
