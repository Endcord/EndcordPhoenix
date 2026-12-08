// HopOn: Endcord's HopOn on Phoenix. When a message in the channel you last typed in matches your expression, the
// address you set opens (a game launcher's link by default), at most once a minute. Not for your own messages or people
// you blocked.

const COOLDOWN_MS = 60000;

export default definePlugin({
    name: "HopOn",
    description: "Hop on! Opens a configurable URL when a message matches a custom regex in the current channel.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Fun"],
    settings: {
        regex: { type: "string", default: "hop on (?:fortnite|fn)", description: "Regex to trigger on" },
        url: {
            type: "string",
            default: "com.epicgames.launcher://apps/fn%3A4fe75bbc5a674f4f9b356b5c90567da5%3AFortnite?action=launch&silent=true",
            description: "URL to open"
        }
    },
    start(ctx) {
        let lastOpened = 0;
        let trigger = { source: null, regex: null };
        const blocked = new Set();
        ctx.gateway.on("READY", ready => {
            blocked.clear();
            for (const relationship of ready.relationships ?? []) if (Number(relationship.type) === 2) blocked.add(String(relationship.id));
        });
        ctx.gateway.on("RELATIONSHIP_ADD", relationship => Number(relationship.type) === 2 && blocked.add(String(relationship.id)));
        ctx.gateway.on("RELATIONSHIP_REMOVE", relationship => blocked.delete(String(relationship.id)));
        const regexFor = source => {
            if (trigger.source !== source) {
                let regex = null;
                try {
                    regex = new RegExp(source, "i");
                } catch {
                    ctx.log.warn("The trigger isn't a valid regular expression");
                }
                trigger = { source, regex };
            }
            return trigger.regex;
        };
        ctx.gateway.on("MESSAGE_CREATE", message => {
            if (message.author?.id === ctx.discord.me()?.id || blocked.has(String(message.author?.id))) return;
            if (String(message.channel_id) !== ctx.discord.currentChannel()) return;
            const regex = regexFor(ctx.settings.regex);
            if (!regex || !message.content || !regex.test(message.content)) return;
            if (Date.now() - lastOpened < COOLDOWN_MS) return;
            lastOpened = Date.now();
            ctx.ui.open(ctx.settings.url);
        });
    }
});
