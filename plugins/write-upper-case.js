// WriteUpperCase: Endcord's WriteUpperCase on Phoenix. The first letter of each sentence you send is made uppercase,
// except sentences starting with one of the words you list.

export default definePlugin({
    name: "WriteUpperCase",
    description: "Changes the first Letter of each Sentence in Message Inputs to Uppercase",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Appearance", "Customisation", "Chat"],
    settings: {
        blockedWords: { type: "string", default: "http, https, ok", description: "Strings not to capitalise (separate with a comma)" }
    },
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" },  request => {
            const content = request.body?.content;
            if (!content) return;
            // Commas with or without spaces; an empty list blocks nothing (an empty word would block everything)
            const blocked = String(ctx.settings.blockedWords ?? "").split(",").map(word => word.trim()).filter(Boolean);
            const sentences = content.split(/(?<=[.!?]+['")\]]*)(\s+)/);
            const changed = sentences
                .map((element, i) => {
                    if (i % 2 === 1) return element;
                    if (!blocked.some(word => element.toLowerCase().startsWith(word.toLocaleLowerCase()))) return element.charAt(0).toUpperCase() + element.slice(1);
                    return element;
                })
                .join("");
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        });
    }
});
