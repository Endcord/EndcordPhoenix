// /timestamp stands in for Endcord's picker button in the chat bar.

const FORMATS = ["t", "T", "d", "D", "f", "F", "s", "S", "R"];

// today at that time, or tomorrow if it has passed
function parseTime(time) {
    const match = /^`(\d{1,2}):(\d{2}) ?(AM|PM)?`$/i.exec(time);
    if (!match) return time;
    let hours = Number(match[1]);
    const minutes = Number(match[2]);
    const half = match[3]?.toUpperCase();
    if (half) {
        if (hours < 1 || hours > 12) return time;
        hours = (hours % 12) + (half === "PM" ? 12 : 0);
    }
    if (hours > 24 || minutes > 59 || (hours === 24 && minutes > 0)) return time;
    const at = new Date();
    at.setHours(hours, minutes, 0, 0);
    let seconds = at.getTime() / 1000;
    if (Date.now() / 1000 > seconds) seconds += 86400;
    return `<t:${Math.round(seconds)}:t>`;
}

// "2026-12-24 18:00", "2026-12-24" or "18:00" (today), in local time
function parseDate(text) {
    const match = /^(?:(\d{4})-(\d{1,2})-(\d{1,2}))?(?:[ T]?(\d{1,2}):(\d{2})(?::(\d{2}))?)?$/.exec(text.trim());
    if (!match || (!match[1] && !match[4])) return null;
    const at = new Date();
    if (match[1]) at.setFullYear(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
    at.setHours(match[4] ? Number(match[4]) : 0, match[5] ? Number(match[5]) : 0, match[6] ? Number(match[6]) : 0, 0);
    const seconds = Math.round(at.getTime() / 1000);
    return Number.isFinite(seconds) ? seconds : null;
}

export default definePlugin({
    apiVersion: 2,
    name: "SendTimestamps",
    description: "Sends times that show in everyone's own time zone. Write a time in backticks or use /timestamp.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "messages",
    tags: ["Chat", "Commands"],
    permissions: ["requests", "ui-actions"],
    settings: {
        replaceMessageContents: { type: "boolean", default: true, description: "Turn times in backticks, like `18:30`, into timestamps" }
    },
    start(ctx) {
        const handle = request => {
            const content = request.body?.content;
            if (!ctx.settings.replaceMessageContents || typeof content !== "string") return;
            const changed = content.replace(/`\d{1,2}:\d{2} ?(?:AM|PM)?`/gi, parseTime);
            if (changed !== content) return { ...request, body: { ...request.body, content: changed } };
        };
        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, handle);
        ctx.http.onRequest({ method: "PATCH", path: "/channels/:id/messages/:id" }, handle);
        ctx.commands.register({
            name: "timestamp",
            description: "Send a time everyone sees in their own time zone: /timestamp 2026-12-24 18:00 R",
            options: [{ name: "when", description: "YYYY-MM-DD HH:MM, a date, or a time, then a format letter", type: "string", required: true }],
            execute: args => {
                const words = String(args.when).trim().split(/\s+/);
                const format = FORMATS.includes(words[words.length - 1]) ? words.pop() : "";
                const seconds = parseDate(words.join(" "));
                if (seconds === null) {
                    ctx.ui.toast("Write it as 2026-12-24 18:00, 2026-12-24 or 18:00, then a format letter if you like.");
                    return;
                }
                return `<t:${seconds}${format && `:${format}`}>`;
            }
        });
    }
});
