// Activity Heatmap: the hours you are actually around, as a 7 by 24 grid. It only counts message timestamps, so it says
// when a conversation happened, not what was said.

export default definePlugin({
    name: "Activity Heatmap",
    description: "Builds a local day-by-hour heatmap from the messages you receive.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "data",
    tags: ["new"],
    settings: {
        ignoreBots: { type: "boolean", default: true, description: "Leave bot messages out of the heatmap" }
    },
    stop() {
        if (this?._flush) this._flush(true);
    },
    start(ctx) {
        let matrix = ctx.storage.get("matrix");
        if (!Array.isArray(matrix) || matrix.length !== 7) matrix = Array.from({ length: 7 }, () => Array(24).fill(0));
        let total = ctx.storage.get("total") ?? 0;
        let dirty = 0;
        const flush = force => {
            if (!dirty && !force) return;
            dirty = 0;
            ctx.storage.set("matrix", matrix);
            ctx.storage.set("total", total);
            ctx.storage.set("updatedAt", new Date().toISOString());
        };
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (!message?.author || (ctx.settings.ignoreBots && message.author.bot)) return;
            const at = message.timestamp ? new Date(message.timestamp) : new Date();
            if (Number.isNaN(at.getTime())) return;
            matrix[at.getDay()][at.getHours()] += 1;
            total += 1;
            dirty += 1;
            if (dirty >= 10) flush();
        });
        this._flush = flush;
        ctx.log.info(`heatmap ready with ${total} message(s)`);
    }
});
