const label = value => String(value || "Unknown").replace(/\s+/g, " ").trim().slice(0, 60);

export default definePlugin({
    apiVersion: 2,
    name: "Place Finder",
    description: "Find observed servers and channels by name or ID without opening them",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Servers", "Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        const register = (kind, command, format) => {
            let query, after;
            ctx.commands.register({
                name: command,
                description: `Search observed ${kind === "guild" ? "servers" : "channels"}; use --next for more`,
                options: [{ name: "query", description: "Name or ID", type: "string" }],
                execute: args => {
                    const input = (args.query || "").trim();
                    if (input !== "--next") {
                        query = input.toLowerCase();
                        after = undefined;
                    } else if (!after) {
                        ctx.ui.toast("No more results. Start another search.");
                        return "";
                    }
                    if (!query || query.length > 128) {
                        ctx.ui.toast(`Write /${command} name or ID.`);
                        return "";
                    }
                    const matches = [];
                    for (let n = 0; n < 4; n++) {
                        const page = ctx.state.list(kind, { after, limit: 64 });
                        for (const [i, row] of page.entries.entries()) {
                            if (row.unavailable || !(row.id === query || row.name?.toLowerCase().includes(query))) continue;
                            matches.push(format(row));
                            if (matches.length === 6) {
                                after = i + 1 < page.entries.length || page.next ? row.key : undefined;
                                break;
                            }
                        }
                        if (matches.length === 6) break;
                        after = page.next || undefined;
                        if (!after) break;
                    }
                    ctx.ui.toast(["Observed matches:", ...(matches.length ? matches : ["None on this page."]), after && `More to scan: /${command} --next`].filter(Boolean).join("\n"));
                    return "";
                }
            });
        };
        register("guild", "findserver", guild => `${label(guild.name)} (${guild.id})`);
        register("channel", "findchannel", channel => {
            const guild = channel.guild_id && ctx.state.get("guild", channel.guild_id);
            return `${label(channel.name || (channel.type === 1 ? "DM" : channel.type === 3 ? "Group DM" : "Channel"))} (${channel.id})${guild ? ` · ${label(guild.name)}` : ""}`;
        });
    }
});
