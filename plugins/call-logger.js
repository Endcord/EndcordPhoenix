// Call Logger: keeps a note of DM calls when they start and end, with how long they lasted. Useful when a call drops and
// you want to know whether it was one minute or forty.

export default definePlugin({
    name: "Call Logger",
    description: "Keeps a history of direct-message calls, including when they started, ended, and how long they lasted.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "social",
    tags: [],
    settings: {
        toast: { type: "boolean", default: true, description: "Notify when a call starts or ends" },
        history: { type: "number", default: 100, min: 10, max: 500, description: "How many calls to keep" }
    },
    start(ctx) {
        const active = new Map();
        const save = entry => {
            const list = ctx.storage.get("calls") ?? [];
            list.push(entry);
            ctx.storage.set("calls", list.slice(-ctx.settings.history));
        };
        ctx.gateway.on("CALL_CREATE", call => {
            const key = call.channel_id ?? call.message_id ?? String(Date.now());
            active.set(key, { started: new Date().toISOString(), ringing: Array.isArray(call.ringing) ? call.ringing : [] });
            if (ctx.settings.toast) ctx.ui.toast("A direct call is ringing");
        });
        ctx.gateway.on("CALL_UPDATE", call => {
            const key = call.channel_id ?? call.message_id ?? String(Date.now());
            if (!active.has(key) && call.ringing !== undefined) {
                active.set(key, { started: new Date().toISOString(), ringing: [] });
            }
        });
        ctx.gateway.on("CALL_DELETE", call => {
            const key = call.channel_id ?? call.message_id;
            const before = active.get(key);
            active.delete(key);
            const ended = new Date();
            const startedAt = before?.started ? new Date(before.started) : null;
            const seconds = startedAt ? Math.max(0, Math.round((ended - startedAt) / 1000)) : null;
            if (ctx.settings.toast) {
                const duration = seconds === null ? "" : seconds >= 60 ? ` after ${Math.round(seconds / 60)} min` : ` after ${seconds}s`;
                ctx.ui.toast(`Call ended${duration}`);
            }
            save({ channelId: call.channel_id ?? null, startedAt: before?.started ?? null, endedAt: ended.toISOString(), seconds });
        });
    }
});
