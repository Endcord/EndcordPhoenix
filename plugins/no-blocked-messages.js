// NoBlockedMessages: Endcord's NoBlockedMessages on Phoenix. Messages from people you blocked (and, if you like, people
// you ignore) never reach Discord while it runs, so there is no "blocked message" line, unread mark or ping for them.
// Messages Discord loads from history are drawn by Phoenix itself and still show its collapsed line.

export default definePlugin({
    name: "NoBlockedMessages",
    description: "Hides all blocked/ignored messages from chat completely",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "filters",
    tags: ["Accessibility", "Chat"],
    settings: {
        applyToIgnoredUsers: { type: "boolean", default: true, description: "Additionally apply to 'ignored' users" }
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
