// Calculator: Endcord's Calculator on Phoenix. Typed as a message, "/calc …" is sent as what the command makes of it (Phoenix's own command list doesn't take Endcord's, so the command is read from the message as you send it).

export default definePlugin({
    name: "Calculator",
    description: "/calc does quick maths right in the chat box.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility"],
    start(ctx) {
        ctx.commands.register({
            name: "calc",
            description: "Evaluate a maths expression (+ - * / % and parentheses)",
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
