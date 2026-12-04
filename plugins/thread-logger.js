// Thread Logger: a thread is a channel that comes and goes quietly. This records thread creation and deletion, including
// the parent channel when Discord sends it.

export default definePlugin({
    name: "Thread Logger",
    description: "Keeps a history of threads created and deleted in your servers.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: [],
    settings: {
        toast: { type: "boolean", default: false, description: "Notify when a thread is created or deleted" },
        history: { type: "number", default: 200, min: 20, max: 2000, description: "How many threads to keep" }
    },
    start(ctx) {
        const guilds = new Map();
        ctx.gateway.on("GUILD_CREATE", guild => {
            if (guild?.id) guilds.set(guild.id, guild.name ?? guild.id);
        });
        const add = (kind, thread) => {
            const guild = guilds.get(thread.guild_id) ?? thread.guild_id ?? "direct";
            const name = thread.name ?? thread.id;
            if (ctx.settings.toast) ctx.ui.toast(`Thread “${name}” ${kind} in ${guild}`);
            const list = ctx.storage.get("threads") ?? [];
            list.push({ kind, guildId: thread.guild_id ?? null, guild, threadId: thread.id, parentId: thread.parent_id ?? null, name, at: new Date().toISOString() });
            ctx.storage.set("threads", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("THREAD_CREATE", thread => add("created", thread));
        ctx.gateway.on("THREAD_DELETE", thread => add("deleted", thread));
    }
});
