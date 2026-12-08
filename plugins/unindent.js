// Unindent: Endcord's Unindent on Phoenix. Code blocks lose their common leading indentation: in messages you send, and in
// messages you receive, which Endcord does as it draws them.

function unindent(text) {
    // Users can't send tabs, they become spaces, but a bot may: they count as four spaces
    text = text.replace(/\t/g, "    ");
    const minIndent = text.match(/^ *(?=\S)/gm)?.reduce((prev, curr) => Math.min(prev, curr.length), Infinity) ?? 0;
    if (!minIndent || minIndent === Infinity) return text;
    return text.replace(new RegExp(`^ {${minIndent}}`, "gm"), "");
}

function unindentContent(content) {
    return content.replace(/```(.|\n)*?```/g, block => {
        const lines = block.split("\n");
        // Inline code blocks stay as they are
        if (lines.length < 2) return block;
        let suffix = "";
        if (lines[lines.length - 1] === "```") suffix = lines.pop();
        return `${lines[0]}\n${unindent(lines.slice(1).join("\n"))}\n${suffix}`;
    });
}

export default definePlugin({
    name: "Unindent",
    description: "Trims leading indentation from codeblocks",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    start(ctx) {
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" },  request => {
            const content = request.body?.content;
            if (!content?.includes("```")) return;
            const changed = unindentContent(content);
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        });
        const received = message => {
            if (typeof message?.content !== "string" || !message.content.includes("```")) return;
            const changed = unindentContent(message.content);
            if (changed !== message.content) return { ...message, content: changed };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", received);
        ctx.gateway.intercept("MESSAGE_UPDATE", received);
    }
});
