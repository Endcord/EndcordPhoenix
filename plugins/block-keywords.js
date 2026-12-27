// A message whose text or preview has one of your words never reaches Discord, and one edited to have it is deleted.
// Messages Discord loads from history aren't reached.

// Commas inside [...] and {n,m} belong to the regex, not the list
function splitPatterns(input) {
    return input
        .replace(/\[([^\]]*)\]/g, m => m.replace(/,/g, "\u0000"))
        .replace(/\{(\d+,?\d*|,\d+)\}/g, m => m.replace(",", "\u0000"))
        .split(",")
        .map(s => s.replace(/\u0000/g, ",").trim())
        .filter(Boolean);
}

export default definePlugin({
    apiVersion: 2,
    name: "BlockKeywords",
    description: "Hides messages that contain your keywords, as if their sender were blocked",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "filters",
    tags: ["Appearance", "Customization", "Privacy"],
    permissions: ["gateway-write"],
    settings: {
        blockedWords: { type: "string", default: "", description: "Words to block, separated by commas" },
        useRegex: { type: "boolean", default: false, description: "Read each word as a regular expression" },
        caseSensitive: { type: "boolean", default: false, description: "Case sensitive" }
    },
    start(ctx) {
        let keywords = [];
        const build = () => {
            const flags = ctx.settings.caseSensitive ? "" : "i";
            const words = splitPatterns(ctx.settings.blockedWords);
            keywords = ctx.settings.useRegex
                ? words.flatMap(word => {
                      try {
                          return [new RegExp(word, flags)];
                      } catch {
                          ctx.log.warn(`Not a regular expression: ${word}`);
                          return [];
                      }
                  })
                : words.map(word => new RegExp(`\\b${word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\b`, flags));
        };
        build();
        ctx.onSettingsChange(build);
        const field = text => text != null && keywords.some(regex => regex.test(text));
        const blocked = message => keywords.length > 0 && (field(message.content) || (message.embeds ?? []).some(embed => field(embed.description) || field(embed.title)));

        ctx.gateway.intercept("MESSAGE_CREATE", message => (blocked(message) ? null : undefined));
        ctx.gateway.intercept("MESSAGE_UPDATE", message => {
            if (!blocked(message)) return;
            return ctx.gateway.retype("MESSAGE_DELETE", { id: message.id, channel_id: message.channel_id, guild_id: message.guild_id });
        });
    }
});
