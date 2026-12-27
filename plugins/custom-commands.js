const ARGUMENT = /{{(.+?)}}/g;
const TAGS = /^\/tags(?:\s+([\s\S]*))?$/i;
const NAME = /^[a-z0-9_-]{1,32}$/;
const KEY = "tags";

/** The {{name}} and {{name=default}} placeholders in a tag, each once, in order */
function placeholders(message) {
    const found = [];
    for (const [, value] of message.matchAll(ARGUMENT)) {
        const [name, fallback] = value.split("=").map(part => part.trim());
        if (!name || found.some(argument => argument.name === name.toLowerCase())) continue;
        found.push({ name: name.toLowerCase(), fallback: fallback ?? null });
    }
    return found;
}

function fill(message, args) {
    return message
        .replace(ARGUMENT, (whole, value) => {
            const [name, fallback] = value.split("=").map(part => part.trim());
            const given = args[name.toLowerCase()];
            return given !== undefined && given !== "" ? String(given) : fallback ?? whole;
        })
        .replaceAll("\\n", "\n");
}

export default definePlugin({
    apiVersion: 2,
    name: "CustomCommands",
    description: "Make your own commands: /tags create hi Hello {{name=there}}! then /hi sends it. /tags list and /tags delete too.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Customization", "Utility"],
    permissions: ["requests", "ui-actions"],
    start(ctx) {
        const registered = new Map();
        const saved = () => {
            const tags = ctx.storage.get(KEY);
            return tags && typeof tags === "object" && !Array.isArray(tags) ? tags : {};
        };
        const register = (name, message) => {
            registered.get(name)?.();
            const options = placeholders(message).map(argument => ({ name: argument.name, description: argument.name, type: "string", required: argument.fallback === null }));
            registered.set(name, ctx.commands.register({ name, description: name, options, execute: args => fill(message, args) }));
        };
        for (const [name, message] of Object.entries(saved())) {
            // One bad tag mustn't keep the rest from working
            try {
                if (NAME.test(name) && typeof message === "string") register(name, message);
            } catch (error) {
                ctx.log.error(`Couldn't add the tag ${name}: ${error}`);
            }
        }

        const manage = text => {
            const [action = "", name = ""] = text.trim().split(/\s+/);
            const tags = saved();
            switch (action.toLowerCase()) {
                case "create": {
                    const message = text.trim().slice(action.length).trim().slice(name.length).trim();
                    if (!NAME.test(name.toLowerCase()) || !message) return "Write it as /tags create name the message. Names are letters, digits, - and _";
                    if (name.toLowerCase() === "tags") return "A tag can't be called tags, or /tags would stop working";
                    const key = name.toLowerCase();
                    try {
                        register(key, message);
                    } catch (error) {
                        return `Couldn't make /${key}: ${error.message}`;
                    }
                    ctx.storage.set(KEY, { ...tags, [key]: message });
                    return `Made /${key}`;
                }
                case "delete": {
                    const key = name.toLowerCase();
                    if (!(key in tags)) return `There's no tag called ${key}`;
                    const { [key]: _, ...others } = tags;
                    ctx.storage.set(KEY, others);
                    registered.get(key)?.();
                    registered.delete(key);
                    return `Deleted /${key}`;
                }
                case "list": {
                    const names = Object.keys(tags).sort();
                    return names.length ? `Your tags: ${names.map(tag => `/${tag}`).join(", ")}` : "You have no tags yet";
                }
                default:
                    return "Use /tags create, /tags delete or /tags list";
            }
        };

        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, request => {
            const content = request.body?.content;
            if (typeof content !== "string") return;
            const command = TAGS.exec(content.trim());
            if (!command) return;
            ctx.ui.toast(manage(command[1] || ""));
            return { ...request, body: { ...request.body, content: "" } };
        });
    },
    stop() {}
});
