function toIso(text) {
    const match = /^(s|ms) (-?\d{1,16})$/.exec(text);
    if (!match) throw new Error();
    const milliseconds = Number(match[2]) * (match[1] === "s" ? 1000 : 1);
    if (!Number.isSafeInteger(milliseconds)) throw new Error();
    return new Date(milliseconds).toISOString();
}

function toUnix(text) {
    const match = /^((?:\d{4}|[+-]\d{6})-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(?:\.(\d{3}))?Z$/.exec(text);
    if (!match) throw new Error();
    const iso = match[1] + "." + (match[2] ?? "000") + "Z";
    const date = new Date(iso);
    if (date.toISOString() !== iso) throw new Error();
    return String(date.getTime());
}

export default definePlugin({
    apiVersion: 2,
    name: "UnixTime",
    description: "Converts seconds or milliseconds since the Unix epoch to UTC and back",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        for (const [name, transform, usage] of [
            ["unixtime", toIso, "s 1700000000 or ms 1700000000000"],
            ["epochms", toUnix, "2024-01-01T00:00:00Z"]
        ]) {
            ctx.commands.register({
                name,
                description: name === "unixtime" ? "Copy UTC from epoch seconds or milliseconds" : "Copy epoch milliseconds from UTC",
                options: [{ name: "text", description: usage, type: "string" }],
                execute: ({ text }) => {
                    try {
                        if (typeof text !== "string" || text.length > 40) throw new Error();
                        ctx.ui.copy(transform(text));
                        ctx.ui.toast("Converted time copied.");
                    } catch {
                        ctx.ui.toast("Use /" + name + " " + usage);
                    }
                    return "";
                }
            });
        }
    }
});
