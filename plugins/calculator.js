export default definePlugin({
    apiVersion: 2,
    permissions: ["ui-actions"],
    name: "Calculator",
    description: "/calc does quick math in the chat box",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility"],
    start(ctx) {
        ctx.commands.register({
            name: "calc",
            description: "Work out a math expression (+ - * / % and parentheses)",
            options: [{ name: "message", description: "The message", type: "string", required: true }],
            execute: args => {
                const expr = args.message;
                if (!/^[\d\s+\-*/().%]+$/.test(expr)) {
                    ctx.ui.toast("Only numbers and + - * / % ( ) are allowed.");
                    return;
                }
                try {
                    // expr can only hold the maths characters checked above
                    const result = Function(`"use strict";return(${expr})`)();
                    if (typeof result !== "number" || !isFinite(result)) throw new Error();
                    return `\`${expr.trim()}\` = **${result}**`;
                } catch {
                    ctx.ui.toast("Couldn't work that one out.");
                }
            }
        });
    }
});
