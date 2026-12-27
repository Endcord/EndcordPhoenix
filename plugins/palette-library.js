const MAX_PALETTES = 16;

function colors(values) {
    if (!Array.isArray(values) || !values.length || values.length > 8) throw new Error();
    return values.map(value => {
        if (typeof value !== "string" || !/^#[0-9a-f]{6}$/i.test(value)) throw new Error();
        return value.toLowerCase();
    });
}

function parse(entries) {
    if (!Array.isArray(entries) || entries.length > MAX_PALETTES) throw new Error();
    const seen = new Set();
    return entries.map(entry => {
        if (!entry || Object.keys(entry).sort().join(",") !== "colors,name" ||
            typeof entry.name !== "string" || !/^[a-z0-9][a-z0-9_-]{0,23}$/i.test(entry.name)) throw new Error();
        const name = entry.name.toLowerCase();
        if (seen.has(name)) throw new Error();
        seen.add(name);
        return { name, colors: colors(entry.colors) };
    });
}

export default definePlugin({
    apiVersion: 2,
    name: "PaletteLibrary",
    description: "Save, preview and exchange named local color palettes without changing the client theme",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "palettes",
            description: "Manage local preview-only color palettes",
            options: [{ name: "action", description: "add NAME #rrggbb ... | list | preview NAME | copy NAME | remove NAME | import JSON | export", type: "string" }],
            execute: ({ action }) => {
                try {
                    const input = (action || "list").trim();
                    if (input.length > 4000) throw new Error();
                    const entries = parse(ctx.storage.get("palettes") ?? []);
                    if (input === "list") {
                        ctx.ui.toast(entries.length ? entries.map(e => e.name).join(", ") : "No local palettes.");
                    } else if (input === "export") {
                        ctx.ui.copy(JSON.stringify(entries));
                        ctx.ui.toast("Copied local palette JSON.");
                    } else if (input.startsWith("add ")) {
                        const [, name, ...values] = input.split(/\s+/);
                        const next = parse([...entries, { name, colors: values }]);
                        ctx.storage.set("palettes", next);
                        ctx.ui.toast("Palette saved locally.");
                    } else if (input.startsWith("import ")) {
                        const incoming = parse(JSON.parse(input.slice(7)));
                        ctx.storage.set("palettes", parse([...entries, ...incoming]));
                        ctx.ui.toast("Imported local palettes. No client theme was changed.");
                    } else {
                        const match = /^(preview|copy|remove) ([a-z0-9][a-z0-9_-]{0,23})$/i.exec(input);
                        const entry = match && entries.find(e => e.name === match[2].toLowerCase());
                        if (!entry) throw new Error();
                        if (match[1] === "remove") {
                            ctx.storage.set("palettes", entries.filter(e => e !== entry));
                            ctx.ui.toast("Palette removed.");
                        } else if (match[1] === "copy") {
                            ctx.ui.copy(entry.colors.join(" "));
                            ctx.ui.toast("Palette colors copied.");
                        } else {
                            ctx.ui.toast(`${entry.name}: ${entry.colors.join(" ")} (preview only)`);
                        }
                    }
                } catch {
                    ctx.ui.toast("Use list, add, preview, copy, remove, import or export. Up to 16 unique palettes, 8 hex colors each.");
                }
                return "";
            }
        });
    }
});
