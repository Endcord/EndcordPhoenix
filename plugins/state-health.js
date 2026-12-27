export default definePlugin({
    apiVersion: 2,
    name: "State Health",
    description: "Inspect the local observed state cache size and truncation",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "statehealth",
            description: "Inspect the local observed state cache size and truncation",
            options: [],
            execute: (args, where) => {
                const info = ctx.state.info();
                const lines = Object.entries(info.counts).map(([kind, count]) => `${kind}: ${count}${info.truncated.includes(kind) ? " (truncated)" : ""}`);
                ctx.ui.toast([`Observed state: ${info.ready ? "READY received" : "Waiting for READY"}`, ...lines, "Local snapshot only; missing entries do not prove absence."].join("\n"));
                return "";
            }
        });
    }
});
