// Mention Notifier: a quiet notification when a message mentions you or @everyone, including from servers you muted.

export default definePlugin({
    name: "Mention Notifier",
    description: "Notifies you when someone mentions you or pings @everyone, and keeps the recent mentions.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["popular"],
    settings: {
        everyone: { type: "boolean", default: true, description: "Notify for @everyone and @here" },
        ignoreBots: { type: "boolean", default: true, description: "Leave mentions from bots alone" },
        content: { type: "boolean", default: true, description: "Put a short piece of the message in the notification" },
        history: { type: "number", default: 150, min: 10, max: 1000, description: "How many mentions to keep" }
    },
    start(ctx) {
        const snippet = text => String(text ?? "").replace(/\s+/g, " ").trim().slice(0, 120);
        const mentionsMe = (message, me) => Array.isArray(message.mentions) && Boolean(me) && message.mentions.some(user => user.id === me.id);
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (!message?.author || (ctx.settings.ignoreBots && message.author.bot)) return;
            const me = ctx.discord.me();
            if (me && message.author.id === me.id) return;
            const direct = mentionsMe(message, me);
            const everyone = ctx.settings.everyone && Boolean(message.mention_everyone);
            if (!direct && !everyone) return;
            const author = message.author.global_name || message.author.username;
            const kind = direct ? "mentioned you" : "pinged @everyone";
            const detail = ctx.settings.content ? `: ${snippet(message.content)}` : "";
            ctx.ui.toast(`${author} ${kind}${detail}`);
            const list = ctx.storage.get("mentions") ?? [];
            list.push({ author: { id: message.author.id, username: author }, channelId: message.channel_id, guildId: message.guild_id ?? null, everyone, content: snippet(message.content), at: new Date().toISOString() });
            ctx.storage.set("mentions", list.slice(-ctx.settings.history));
        });
    }
});
