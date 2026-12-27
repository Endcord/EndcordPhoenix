function toBold(text) {
    return [...text].map(ch => {
        const c = ch.codePointAt(0);
        if (c >= 65 && c <= 90) return String.fromCodePoint(0x1d400 + c - 65);
        if (c >= 97 && c <= 122) return String.fromCodePoint(0x1d41a + c - 97);
        if (c >= 48 && c <= 57) return String.fromCodePoint(0x1d7ce + c - 48);
        return ch;
    }).join("");
}

export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "BoldText",
    description: "/bold writes your message in Unicode bold, which works where Markdown doesn't",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({ name: "bold", description: "Write your text in Unicode bold", options: [{ name: "message", description: "The message", type: "string", required: true }], execute: args => toBold(args.message) });
    }
});
