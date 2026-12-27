function parse(text) {
    const rows = [], row = [];
    let cell = "", quoted = false, closed = false;
    const push = () => {
        if (row.length === 12) throw new Error();
        row.push(cell);
        cell = "";
        closed = false;
    };
    const finish = () => {
        push();
        if (rows.length === 32 || (rows.length && row.length !== rows[0].length)) throw new Error();
        rows.push(row.splice(0));
    };
    for (let i = 0; i < text.length; i++) {
        const char = text[i];
        if (quoted) {
            if (char === '"') {
                if (text[i + 1] === '"') {
                    cell += '"';
                    i++;
                } else {
                    quoted = false;
                    closed = true;
                }
            } else cell += char;
        } else if (char === ",") push();
        else if (char === "\r" || char === "\n") {
            if (char === "\r" && text[i + 1] === "\n") i++;
            finish();
        } else if (char === '"' && !cell && !closed) quoted = true;
        else {
            if (closed || char === '"') throw new Error();
            cell += char;
        }
    }
    if (quoted) throw new Error();
    finish();
    return rows;
}

const escape = cell => cell.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/[\\|`*_~\[\]()!]/g, c => "\\" + c).replace(/\r\n|\r|\n/g, "<br>");
const line = row => "| " + row.map(escape).join(" | ") + " |";

export default definePlugin({
    apiVersion: 2,
    name: "CSVTable",
    description: "Converts pasted CSV to a Markdown table for copying to documents and editors",
    authors: [{ name: "rootpoi" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "new"],
    permissions: ["clipboard", "ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "csvtable",
            description: "Copy a Markdown table, using the first CSV row as headers",
            options: [{ name: "csv", description: "CSV text (at most 32 rows and 12 columns)", type: "string" }],
            execute: ({ csv }) => {
                try {
                    if (typeof csv !== "string" || !csv || csv.length > 4000 || /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f]/.test(csv)) throw new Error();
                    const [header, ...rows] = parse(csv);
                    const table = [line(header), line(header.map(() => "---")), ...rows.map(line)].join("\n");
                    if (table.length > 16000) throw new Error();
                    ctx.ui.copy(table);
                    ctx.ui.toast("Markdown table copied.");
                } catch {
                    ctx.ui.toast("Use valid, rectangular CSV of at most 32 rows and 12 columns.");
                }
                return "";
            }
        });
    }
});
