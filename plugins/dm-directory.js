export default definePlugin({
    apiVersion: 2,
    name: "DM Directory",
    description: "List locally observed direct and group message channel IDs",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["state", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "dmdirectory",
            description: "List locally observed direct and group message channel IDs",
            options: [{ name: "page", type: "string", description: "Page number" }],
            execute: (args, where) => {
                let after;
                const channels = [];
                for (let i = 0; i < 8; i++) {
                    const page = ctx.state.list("channel", { after, limit: 128 });
                    channels.push(...page.entries.filter(channel => !channel.guild_id && [1, 3].includes(channel.type)));
                    after = page.next;
                    if (!after) break;
                }
                const pages = Math.max(1, Math.ceil(channels.length / 8));
                const number = Number(args.page || "1");
                if (!Number.isInteger(number) || number < 1 || number > pages) {
                    ctx.ui.toast(`Choose a page from 1 to ${pages}.`);
                    return "";
                }
                const lines = channels.slice((number - 1) * 8, number * 8).map(channel => {
                    const name = channel.name ? ` ${channel.name.replace(/\s+/g, " ").slice(0, 48)}` : "";
                    return `${channel.type === 3 ? "Group DM" : "DM"}${name}: ${channel.id}`;
                });
                const partial = after || ctx.state.info().truncated.includes("channel");
                ctx.ui.toast([`Observed DM channels (${number}/${pages}):`, ...lines, !lines.length && "No DM channels observed.", partial && "Partial channel scan."].filter(Boolean).join("\n"));
                return "";
            }
        });
    }
});
