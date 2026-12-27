// Discord colors text only inside an ansi code block, using these escape codes
const COLORS = { gray: 30, red: 31, green: 32, yellow: 33, blue: 34, pink: 35, cyan: 36, white: 37 };
const BACKGROUNDS = { navy: 40, orange: 41, slate: 42, teal: 43, gray: 44, indigo: 45, silver: 46, white: 47 };
const STYLES = { bold: 1, underline: 4 };
const ESCAPE = String.fromCharCode(27);
const ZERO_WIDTH_SPACE = String.fromCharCode(0x200b);

function colorize(text, color, background, style) {
    const codes = [STYLES[style] ?? 0, COLORS[color] ?? COLORS.white];
    const bg = BACKGROUNDS[background];
    if (bg) codes.push(bg);
    // Break up ``` so it can't close the block early
    const safe = text.replace(/`(?=``)/g, `\`${ZERO_WIDTH_SPACE}`);
    const lines = safe.split("\n").map(line => `${ESCAPE}[${codes.join(";")}m${line}${ESCAPE}[0m`);
    return `\`\`\`ansi\n${lines.join("\n")}\n\`\`\``;
}

export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "ColorText",
    description: "/color writes your message in color using an ANSI code block",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Commands", "Fun"],
    start(ctx) {
        ctx.commands.register({
            name: "color",
            description: "Send your message in color: /color <color> [background] [bold|underline] <message>",
            options: [{ name: "words", description: "Color, then optional background and style, then the message", type: "string", required: true }],
            execute: args => {
                const words = args.words.split(/ +/);
                const color = words.shift().toLowerCase();
                if (!(color in COLORS)) {
                    ctx.ui.toast(`/color takes one of: ${Object.keys(COLORS).join(", ")}`);
                    return;
                }
                let background;
                let style;
                if (words.length > 1 && words[0].toLowerCase() in BACKGROUNDS) background = words.shift().toLowerCase();
                if (words.length > 1 && words[0].toLowerCase() in STYLES) style = words.shift().toLowerCase();
                const message = words.join(" ");
                if (!message) return;
                return colorize(message, color, background, style);
            }
        });
    }
});
