// BlockKeywords: Endcord's BlockKeywords on Phoenix. A message whose text, or the title or description of one of its
// previews, has one of your words never reaches Discord, as if its sender were blocked; a message edited to have one
// is taken away. Words are matched whole, or as regular expressions with the option on. (Messages Discord loads from
// history aren't reached.)

function splitPatterns(input) {
    return input
        .replace(/\[([^\]]*)\]/g, m => m.replace(/,/g, "\u0000"))
        .replace(/\{(\d+,?\d*|,\d+)\}/g, m => m.replace(",", "\u0000"))
        .split(",")
        .map(s => s.replace(/\u0000/g, ",").trim())
        .filter(Boolean);
}

export default definePlugin({
    name: "BlockKeywords",
    description: "Blocks messages containing specific user-defined keywords, as if the user sending them was blocked.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "filters",
    tags: ["Appearance", "Customisation", "Privacy"],
    settings: {
        blockedWords: { type: "string", default: "", description: "Comma-separated list of words to block" },
        useRegex: { type: "boolean", default: false, description: "Use each value as a regular expression when checking message content (advanced)" },
        caseSensitive: { type: "boolean", default: false, description: "Whether to use a case sensitive search or not" }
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
