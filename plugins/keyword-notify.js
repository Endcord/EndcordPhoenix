// Matches a message's text and its previews' titles and descriptions. A user on the whitelist counts even as a bot.

const escape = text => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

export default definePlugin({
    apiVersion: 2,
    name: "KeywordNotify",
    description: "Notifies you when a message matches your keywords or regexes",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "notifications",
    tags: ["Notifications", "Chat"],
    permissions: ["gateway-read", "clipboard", "ui-actions"],
    settings: {
        keywords: { type: "string", default: "", description: "Keywords or regular expressions, separated by commas" },
        regex: { type: "boolean", default: false, description: "Read each one as a regular expression" },
        caseSensitive: { type: "boolean", default: false, description: "Case sensitive" },
        ignoreBots: { type: "boolean", default: true, description: "Ignore messages from bots" },
        whitelist: { type: "string", default: "", description: "Only in these servers, channels or from these users (IDs, comma separated)" },
        blacklist: { type: "string", default: "", description: "Never in these servers, channels or from these users (IDs, comma separated)" },
        amountToKeep: { type: "number", default: 50, min: 1, max: 1000, description: "Messages to keep in the log" },
        retentionDays: { type: "number", default: 7, min: 0, max: 90, description: "Days to keep matched messages on disk (0 disables the saved log)" }
    },
    actions: {
        copy: { label: "Copy log", description: "Copy the messages that matched" },
        clear: { label: "Clear log", description: "Forget the messages that matched" }
    },
    start(ctx) {
        // Names of people, channels and servers, as Discord sends them this session
        const names = new Map();
        const channels = new Map();
        const guilds = new Map();
        const person = user => {
            if (user?.id && (user.global_name || user.username)) names.set(String(user.id), user.global_name || user.username);
        };
        const learnGuild = guild => {
            guilds.set(String(guild.id), guild.properties?.name ?? guild.name ?? "a server");
            for (const channel of [...(guild.channels ?? []), ...(guild.threads ?? [])]) channels.set(String(channel.id), { name: channel.name, guildId: String(guild.id), type: channel.type });
            for (const member of guild.members ?? []) person(member.user);
        };
        ctx.gateway.on("READY", ready => {
            [ready.user, ...(ready.users ?? [])].forEach(person);
            (ready.guilds ?? []).forEach(learnGuild);
            for (const channel of ready.private_channels ?? []) channels.set(String(channel.id), { name: channel.name, guildId: null, type: channel.type });
            for (const relationship of ready.relationships ?? []) person(relationship.user);
        });
        ctx.gateway.on("GUILD_CREATE", learnGuild);
        ctx.gateway.on("CHANNEL_CREATE", channel => channels.set(String(channel.id), { name: channel.name, guildId: channel.guild_id ? String(channel.guild_id) : null, type: channel.type }));
        ctx.gateway.on("THREAD_CREATE", channel => channels.set(String(channel.id), { name: channel.name, guildId: String(channel.guild_id), type: channel.type }));
        const nameOf = id => names.get(String(id)) ?? String(id);
        const placeOf = channelId => {
            const channel = channels.get(String(channelId));
            if (!channel) return "a chat";
            if (channel.guildId) return `${guilds.get(channel.guildId) ?? "a server"}#${channel.name ?? "channel"}`;
            return channel.name || "their dms";
        };

        const retained = entries => {
            const days = Math.min(90, Math.max(0, Math.floor(ctx.settings.retentionDays)));
            if (!days || !Array.isArray(entries)) return [];
            const cutoff = Date.now() - days * 86_400_000;
            return entries.filter(entry => Date.parse(entry?.at) >= cutoff).slice(0, ctx.settings.amountToKeep);
        };
        const pruneLog = () => {
            const saved = ctx.storage.get("log");
            if (saved === undefined) return [];
            const log = retained(saved);
            if (!log.length) ctx.storage.delete("log");
            else if (log.length !== saved.length) ctx.storage.set("log", log);
            return log;
        };
        pruneLog();
        ctx.onSettingsChange(key => {
            if (key === "retentionDays" || key === "amountToKeep") pruneLog();
        });
        setInterval(pruneLog, 60 * 60 * 1000);

        const ids = key => ctx.settings[key].split(",").map(id => id.trim()).filter(Boolean);
        const patterns = () => {
            const flags = ctx.settings.caseSensitive ? "" : "i";
            return ctx.settings.keywords
                .split(",")
                .map(word => word.trim())
                .filter(Boolean)
                .flatMap(word => {
                    try {
                        return [new RegExp(ctx.settings.regex ? word : `\\b${escape(word)}\\b`, flags)];
                    } catch {
                        return [];
                    }
                });
        };
        ctx.gateway.on("MESSAGE_CREATE", message => {
            person(message.author);
            if (!message.author || message.author.id === ctx.discord.me()?.id) return;
            const where = [String(message.guild_id ?? ""), String(message.channel_id), String(message.author.id)];
            const white = ids("whitelist");
            if (white.length && !where.some(id => white.includes(id))) return;
            if (where.some(id => ids("blacklist").includes(id))) return;
            if (message.author.bot && ctx.settings.ignoreBots && !white.includes(String(message.author.id))) return;
            const texts = [message.content ?? "", ...(message.embeds ?? []).flatMap(embed => [embed.title ?? "", embed.description ?? ""])];
            const hit = patterns().find(pattern => texts.some(text => pattern.test(text)));
            if (!hit) return;
            const who = message.author.global_name ?? message.author.username;
            ctx.ui.toast(`${who} in ${placeOf(message.channel_id)}: ${String(message.content ?? "").slice(0, 200)}`);
            if (ctx.settings.retentionDays > 0) {
                const saved = retained(ctx.storage.get("log"));
                saved.unshift({ id: message.id, channelId: message.channel_id, guildId: message.guild_id ?? null, author: who, content: message.content, at: new Date().toISOString() });
                const log = retained(saved);
                if (log.length) ctx.storage.set("log", log);
            }
        });
        ctx.ui.onAction("copy", () => {
            const log = pruneLog();
            ctx.ui.copy(log.map(entry => `[${entry.at}] ${entry.author}: ${entry.content} (https://discord.com/channels/${entry.guildId ?? "@me"}/${entry.channelId}/${entry.id})`).join("\n"));
            ctx.ui.toast(`${log.length} matched message${log.length === 1 ? "" : "s"} copied`);
        });
        ctx.ui.onAction("clear", () => {
            ctx.storage.delete("log");
            ctx.ui.toast("Log cleared");
        });
    }
});
