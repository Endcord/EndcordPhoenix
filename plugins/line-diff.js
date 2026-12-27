function diff(before, after) {
    const lengths = Array.from({ length: before.length + 1 }, () => new Uint16Array(after.length + 1));
    for (let i = before.length - 1; i >= 0; i--) {
        for (let j = after.length - 1; j >= 0; j--) {
            lengths[i][j] = before[i] === after[j] ? 1 + lengths[i + 1][j + 1] : Math.max(lengths[i + 1][j], lengths[i][j + 1]);
        }
    }
    const result = [];
    let i = 0, j = 0;
    while (i < before.length || j < after.length) {
        if (i < before.length && j < after.length && before[i] === after[j]) {
            result.push("  " + before[i++]);
            j++;
        } else if (i < before.length && (j === after.length || lengths[i + 1][j] >= lengths[i][j + 1])) {
            result.push("- " + before[i++]);
        } else {
            result.push("+ " + after[j++]);
        }
    }
    return result.join("\n");
}

export default definePlugin({
    apiVersion: 2,
    name: "LineDiff",
    description: "Compares two text blocks separated by a line containing === and copies a line-by-line diff",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "linediff",
            description: "Copy a diff of two blocks separated by a line containing ===",
            options: [{ name: "text", description: "Old text, separator line, new text", type: "string" }],
            execute: ({ text }) => {
                if (typeof text !== "string" || !text || text.length > 6000) {
                    ctx.ui.toast("Paste up to 6000 characters, with a line containing === between the two blocks.");
                    return "";
                }
                const lines = text.split(/\r\n|\n|\r/);
                const at = lines.indexOf("===");
                if (at < 0 || lines.lastIndexOf("===") !== at || at > 100 || lines.length - at - 1 > 100) {
                    ctx.ui.toast("Use one separator line containing === and at most 100 lines per block.");
                    return "";
                }
                ctx.ui.copy(diff(lines.slice(0, at), lines.slice(at + 1)));
                ctx.ui.toast("Diff copied.");
                return "";
            }
        });
    }
});
