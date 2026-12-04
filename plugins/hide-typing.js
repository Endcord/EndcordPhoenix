// Hide Typing: nobody shows as typing. Your own typing is untouched; Silent Typing is the one for that.

export default definePlugin({
    name: "Hide Typing",
    description: "Stops showing who is typing, everywhere or only in servers or DMs.",
    authors: [{ name: "Endcord" }],
    version: "1.0.0",
    category: "privacy",
    tags: ["popular"],
    settings: {
        where: {
            type: "select",
            default: "everywhere",
            description: "Where to hide it",
            options: [
                { label: "Everywhere", value: "everywhere" },
                { label: "Only in servers", value: "servers" },
                { label: "Only in DMs", value: "dms" }
            ]
        }
    },
    start(ctx) {
        ctx.gateway.intercept("TYPING_START", typing => {
            const inServer = Boolean(typing.guild_id);
            const where = ctx.settings.where;
            if (where === "everywhere" || (where === "servers") === inServer) return null;
        });
    }
});
