export default definePlugin({
    apiVersion: 2,
    name: "Friend Finder",
    description: "Find observed friends by username or display name",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "findfriend",
            description: "Find observed friends by username or display name",
            options: [{ name: "query", type: "string", description: "Name or ID", required: true }],
            execute: (args, where) => {
                const query = String(args.query || "").trim().toLowerCase();
                if (!query) {
                    ctx.ui.toast("Enter a name or ID.");
                    return "";
                }
                let after;
                const matches = [];
                let count = 0;
                for (let i = 0; i < 8; i++) {
                    const page = ctx.state.list("relationship", { after, limit: 128 });
                    for (const relationship of page.entries) {
                        if (relationship.type !== 1) continue;
                        const user = ctx.state.get("user", relationship.user_id);
                        if (![user?.username, user?.global_name, relationship.user_id].some(value => String(value || "").toLowerCase().includes(query))) continue;
                        count++;
                        if (matches.length < 8) matches.push(`${(user?.global_name || user?.username || "Unknown name").replace(/\s+/g, " ").slice(0, 48)} (${relationship.user_id})`);
                    }
                    after = page.next;
                    if (!after) break;
                }
                const partial = after || ctx.state.info().truncated.some(kind => kind === "relationship" || kind === "user");
                ctx.ui.toast(["Observed friend matches:", ...matches, !count && "No matches.", count > matches.length && `${count - matches.length} more matches; narrow the search.`, partial && "Partial scan."].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
