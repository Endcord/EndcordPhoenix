export default definePlugin({
    apiVersion: 2,
    name: "Role Finder",
    description: "/findrole searches the observed roles in your command's server, without pinging anyone",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Servers", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        let guildId, query, after;
        ctx.commands.register({
            name: "findrole",
            description: "Find a role by name or ID; --next continues the search",
            options: [{ name: "query", description: "Role", type: "string" }],
            execute: (args, where) => {
                const guild = ctx.state.get("channel", where.channelId)?.guild_id;
                if (!guild) {
                    ctx.ui.toast("Open an observed server channel to search its roles.");
                    return "";
                }
                const input = (args.query || "").trim();
                if (input !== "--next") {
                    guildId = guild;
                    query = input.toLowerCase();
                    after = undefined;
                } else if (!after || guild !== guildId) {
                    ctx.ui.toast("Start a role search in this server first.");
                    return "";
                }
                if (!query || query.length > 128) {
                    ctx.ui.toast("Write /findrole name or ID.");
                    return "";
                }
                const matches = [];
                for (let n = 0; n < 4; n++) {
                    const page = ctx.state.list("role", { guildId, after, limit: 64 });
                    for (const [i, role] of page.entries.entries()) {
                        if (!(role.id === query || role.name?.toLowerCase().includes(query))) continue;
                        const name = (role.name || "Unknown role").replace(/\s+/g, " ").slice(0, 60);
                        matches.push(`${name} (${role.id})${role.color ? ` #${role.color.toString(16).padStart(6, "0")}` : ""}`);
                        if (matches.length === 6) {
                            after = i + 1 < page.entries.length || page.next ? role.key : undefined;
                            break;
                        }
                    }
                    if (matches.length === 6) break;
                    after = page.next || undefined;
                    if (!after) break;
                }
                ctx.ui.toast(["Observed roles:", ...(matches.length ? matches : ["None on this page."]), after && "More to scan: /findrole --next"].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
