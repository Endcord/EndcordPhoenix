// Gateway Inspector: counts the events this session receives, by name. It is the honest answer to "is this plugin even
// seeing anything", and a useful map of what Discord actually sends.

const EVENTS = [
    "READY", "RESUMED", "MESSAGE_CREATE", "MESSAGE_UPDATE", "MESSAGE_DELETE", "MESSAGE_DELETE_BULK",
    "MESSAGE_REACTION_ADD", "MESSAGE_REACTION_REMOVE", "MESSAGE_REACTION_REMOVE_ALL", "MESSAGE_REACTION_REMOVE_EMOJI",
    "TYPING_START", "PRESENCE_UPDATE", "GUILD_CREATE", "GUILD_UPDATE", "GUILD_DELETE", "GUILD_MEMBER_ADD",
    "GUILD_MEMBER_UPDATE", "GUILD_MEMBER_REMOVE", "CHANNEL_CREATE", "CHANNEL_UPDATE", "CHANNEL_DELETE",
    "CHANNEL_PINS_UPDATE", "THREAD_CREATE", "THREAD_UPDATE", "THREAD_DELETE", "GUILD_ROLE_CREATE", "GUILD_ROLE_UPDATE",
    "GUILD_ROLE_DELETE", "INVITE_CREATE", "INVITE_DELETE", "VOICE_STATE_UPDATE", "RELATIONSHIP_ADD",
    "RELATIONSHIP_REMOVE", "RELATIONSHIP_UPDATE", "USER_UPDATE", "GUILD_BAN_ADD", "GUILD_BAN_REMOVE", "CALL_CREATE",
    "CALL_UPDATE", "CALL_DELETE", "GUILD_EMOJIS_UPDATE", "GUILD_STICKERS_UPDATE", "AUTO_MODERATION_ACTION_EXECUTION",
    "GUILD_SCHEDULED_EVENT_CREATE", "GUILD_SCHEDULED_EVENT_UPDATE", "GUILD_SCHEDULED_EVENT_DELETE"
];

export default definePlugin({
    name: "Gateway Inspector",
    description: "Counts the gateway events your client receives so the panel can show what is actually flowing.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "data",
    tags: ["new"],
    settings: {
        keep: { type: "number", default: 60, min: 10, max: 500, description: "How many event names to remember" }
    },
    stop() {
        if (this?._flush) this._flush(true);
    },
    start(ctx) {
        let counts = {};
        let total = 0;
        let dirty = 0;
        const startedAt = new Date().toISOString();
        const flush = force => {
            if (!dirty && !force) return;
            dirty = 0;
            ctx.storage.set("counts", counts);
            ctx.storage.set("total", total);
            ctx.storage.set("startedAt", startedAt);
            ctx.storage.set("updatedAt", new Date().toISOString());
        };
        const hit = event => {
            counts[event] = (counts[event] ?? 0) + 1;
            total += 1;
            dirty += 1;
            if (dirty >= 15) flush();
        };
        const names = Object.keys(counts).sort((a, b) => counts[b] - counts[a]).slice(0, ctx.settings.keep);
        for (const event of EVENTS) ctx.gateway.on(event, () => hit(event));
        this._flush = flush;
        ctx.storage.set("available", names);
        ctx.storage.set("startedAt", startedAt);
        ctx.log.info(`watching ${EVENTS.length} gateway events`);
    }
});
