const ENGINES = {
    Google: "https://www.google.com/search?q=",
    Bing: "https://www.bing.com/search?q=",
    Yahoo: "https://search.yahoo.com/search?p=",
    DuckDuckGo: "https://duckduckgo.com/?q=",
    Baidu: "https://www.baidu.com/s?wd=",
    Yandex: "https://yandex.com/search/?text=",
    Ecosia: "https://www.ecosia.org/search?q=",
    Ask: "https://www.ask.com/web?q=",
    AOL: "https://search.aol.com/aol/search?q=",
    LetMeGoogleThatForYou: "https://letmegooglethat.com/?q="
};

export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "GoogleThat",
    description: "/googlethat sends a search link for your query",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility"],
    settings: {
        hyperlink: { type: "boolean", default: false, description: "Send a masked link with the query as its text" },
        embed: { type: "boolean", default: true, description: "Show the link's preview" },
        defaultEngine: { type: "select", default: "Google", description: "Search engine", options: Object.keys(ENGINES).map(key => ({ label: key, value: key })) },
        customEngineURL: { type: "string", default: "", description: "Custom search URL to use instead (the query goes at the end)" }
    },
    start(ctx) {
        ctx.commands.register({
            name: "googlethat",
            description: "Send a search link",
            options: [{ name: "input", description: "The search query", type: "string", required: true }],
            execute: args => {
                const s = ctx.settings;
                const query = args.input;
                const url = `${s.customEngineURL || ENGINES[s.defaultEngine]}${encodeURIComponent(query)}`;
                if (s.hyperlink && !s.embed) return `[${query}](<${url}>)`;
                if (s.hyperlink) return `[${query}](${url})`;
                if (!s.embed) return `<${url}>`;
                return url;
            }
        });
    }
});
