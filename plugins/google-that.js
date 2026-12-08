// GoogleThat: Endcord's GoogleThat on Phoenix. Typed as a message, "/googlethat …" is sent as what the command makes of it (Phoenix's own command list doesn't take Endcord's, so the command is read from the message as you send it).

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
    name: "GoogleThat",
    description: "Adds a command to send a internet search link",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility"],
    settings: {
        hyperlink: { type: "boolean", default: false, description: "If the sent link should hyperlink with the query as the label" },
        embed: { type: "boolean", default: true, description: "If the sent link should render an embed" },
        defaultEngine: { type: "select", default: "Google", description: "The search engine to use", options: Object.keys(ENGINES).map(key => ({ label: key, value: key })) },
        customEngineURL: { type: "string", default: "", description: "The URL of the Engine you wish to use" }
    },
    start(ctx) {
        ctx.commands.register({
            name: "googlethat",
            description: "send a search engine link",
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
