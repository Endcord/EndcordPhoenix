const id = value => typeof value === "string" && /^[1-9]\d{0,19}$/.test(value) && BigInt(value) <= 0xffffffffffffffffn;
const MAX_BOOKMARKS = 32;

export default definePlugin({
    apiVersion: 2,
    name: "Session Bookmarks",
    description: "Bookmark message links in memory for this session; /bookmarks lists, copies or removes them",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Chat", "Commands", "Utility", "new"],
    permissions: ["gateway-read", "state", "clipboard", "ui-actions"],
    start(ctx) {
        const bookmarks = new Map();
        let sequence = 0;
        const reset = () => { bookmarks.clear(); sequence = 0; };
        ctx.gateway.on("READY", reset);
        ctx.ui.contextMenu("message", { label: "Toggle Session Bookmark" }, message => {
            if (!id(message.id) || !id(message.channelId)) return;
            const key = `${message.channelId}:${message.id}`;
            if (bookmarks.delete(key)) {
                ctx.ui.toast("Bookmark removed.");
                return;
            }
            const channel = ctx.state.get("channel", message.channelId);
            const guild = id(channel?.guild_id) ? channel.guild_id : [1, 3].includes(channel?.type) ? "@me" : null;
            if (!guild) {
                ctx.ui.toast("The channel hasn't been observed, so its link is unknown.");
                return;
            }
            if (bookmarks.size === MAX_BOOKMARKS) {
                ctx.ui.toast("Bookmark limit reached. Remove an entry with /bookmarks remove N.");
                return;
            }
            bookmarks.set(key, { number: ++sequence, channelId: message.channelId, messageId: message.id, link: `https://discord.com/channels/${guild}/${message.channelId}/${message.id}` });
            ctx.ui.toast(`Session bookmark #${sequence} added.`);
        });
        ctx.commands.register({
            name: "bookmarks",
            description: "List, copy, remove or clear session message bookmarks",
            options: [{ name: "action", description: "page N | copy N | remove N | clear", type: "string" }],
            execute: args => {
                const input = (args.action || "").trim();
                if (input === "clear") {
                    reset();
                    ctx.ui.toast("Session bookmarks cleared.");
                    return "";
                }
                const entries = [...bookmarks];
                const change = /^(copy|remove) ([1-9]\d*)$/.exec(input);
                if (change) {
                    const entry = entries.find(([, mark]) => mark.number === Number(change[2]));
                    if (!entry) ctx.ui.toast("No bookmark has that number.");
                    else if (change[1] === "remove") {
                        bookmarks.delete(entry[0]);
                        ctx.ui.toast("Bookmark removed.");
                    } else {
                        ctx.ui.copy(entry[1].link);
                        ctx.ui.toast("Bookmark link copied.");
                    }
                    return "";
                }
                const page = input ? Number(/^page ([1-9]\d*)$/.exec(input)?.[1]) : 1;
                const pages = Math.max(1, Math.ceil(entries.length / 6));
                if (!Number.isInteger(page) || page < 1 || page > pages) {
                    ctx.ui.toast(`Use /bookmarks page 1 to ${pages}, copy N, remove N or clear.`);
                    return "";
                }
                const lines = entries.reverse().slice((page - 1) * 6, page * 6).map(([, bookmark]) => {
                    const channel = ctx.state.get("channel", bookmark.channelId);
                    const name = (channel?.name || bookmark.channelId).replace(/\s+/g, " ").slice(0, 40);
                    return `#${bookmark.number} · ${name} · ${bookmark.messageId}`;
                });
                ctx.ui.toast([`Session bookmarks (${page}/${pages}):`, ...(lines.length ? lines : ["No bookmarks yet."])].join("\n"));
                return "";
            }
        });
    }
});
