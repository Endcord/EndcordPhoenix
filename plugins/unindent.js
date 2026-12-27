// Endcord unindents received messages as it draws them. Phoenix draws its own, so they're changed as they arrive.

function unindent(text) {
    // only bots can send tabs, they count as four spaces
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
    apiVersion: 2,
    name: "Unindent",
    description: "Trims leading indentation from code blocks",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Utility"],
    permissions: ["gateway-write", "requests"],
    start(ctx) {
        const handle = request => {
            const content = request.body?.content;
            if (!content?.includes("```")) return;
            const changed = unindentContent(content);
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, handle);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, handle);
        const received = message => {
            if (typeof message?.content !== "string" || !message.content.includes("```")) return;
            const changed = unindentContent(message.content);
            if (changed !== message.content) return { ...message, content: changed };
        };
        ctx.gateway.intercept("MESSAGE_CREATE", received);
        ctx.gateway.intercept("MESSAGE_UPDATE", received);
    }
});
