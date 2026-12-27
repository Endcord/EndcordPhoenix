const display = value => (value || "Unknown member").replace(/\s+/g, " ").slice(0, 60);
const id = value => /^[1-9]\d{0,19}$/.test(value);

export default definePlugin({
    apiVersion: 2,
    name: "Member Finder",
    description: "Search observed members of your command's server and copy a mention by ID",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "servers",
    tags: ["Commands", "Servers", "Utility", "new"],
    permissions: ["state", "clipboard", "ui-actions"],
    start(ctx) {
        let guildId, query, after;
        const guildAt = where => ctx.state.get("channel", where.channelId)?.guild_id;
        ctx.commands.register({
            name: "findmember",
            description: "Find an observed member by name or ID; --next continues",
            options: [{ name: "query", description: "Member name or ID", type: "string" }],
            execute: (args, where) => {
                const guild = guildAt(where);
                if (!guild) {
                    ctx.ui.toast("Member search needs an observed server channel.");
                    return "";
                }
                const input = (args.query || "").trim();
                if (input !== "--next") {
                    guildId = guild;
                    query = input.toLowerCase();
                    after = undefined;
                } else if (!after || guild !== guildId) {
                    ctx.ui.toast("Start a member search in this server first.");
                    return "";
                }
                if (!query || query.length > 128) {
                    ctx.ui.toast("Write /findmember name or ID.");
                    return "";
                }
                const row = (member, user) => `${display(member.nick || user?.global_name || user?.username)} (${member.user_id})`;
                if (id(query)) {
                    const member = ctx.state.get("member", `${guildId}:${query}`);
                    ctx.ui.toast(member ? row(member, ctx.state.get("user", query)) : "Member hasn't been observed in this server.");
                    return "";
                }
                const matches = [];
                for (let n = 0; n < 2; n++) {
                    const page = ctx.state.list("member", { guildId, after, limit: 32 });
                    for (const [i, member] of page.entries.entries()) {
                        const user = ctx.state.get("user", member.user_id);
                        if (![member.nick, user?.global_name, user?.username].some(name => name?.toLowerCase().includes(query))) continue;
                        matches.push(row(member, user));
                        if (matches.length === 6) {
                            after = i + 1 < page.entries.length || page.next ? member.key : undefined;
                            break;
                        }
                    }
                    if (matches.length === 6) break;
                    after = page.next || undefined;
                    if (!after) break;
                }
                ctx.ui.toast(["Observed members:", ...(matches.length ? matches : ["None on this page."]), after && "More to scan: /findmember --next"].filter(Boolean).join("\n"));
                return "";
            }
        });
        ctx.commands.register({
            name: "copymention",
            description: "Copy an observed member's mention without sending it",
            options: [{ name: "id", description: "Member ID", type: "string" }],
            execute: (args, where) => {
                const guild = guildAt(where);
                if (!guild || !id(args.id || "") || !ctx.state.get("member", `${guild}:${args.id}`)) ctx.ui.toast("Give an observed member ID from this server.");
                else {
                    ctx.ui.copy(`<@${args.id}>`);
                    ctx.ui.toast("Mention copied.");
                }
                return "";
            }
        });
    }
});
