const UNITS = {
    m: { ms: 60000, one: "minute", many: "minutes" },
    h: { ms: 3600000, one: "hour", many: "hours" },
    d: { ms: 86400000, one: "day", many: "days" }
};
const COMMAND = /^\/remindme(?:\s+([\s\S]*))?$/i;
const FORM = /^(\d+)\s*(m|min|mins|minutes?|h|hours?|d|days?)\s+([\s\S]+)$/i;
const KEY = "reminders";
// A timer waits at most 1e9 ms (about 11 days), so a long reminder is reached in steps
const MAX_DELAY = 1e9;

export default definePlugin({
    apiVersion: 2,
    name: "RemindMe",
    description: "/remindme <amount> <m|h|d> <text> shows a notification later. The command isn't sent, and reminders survive restarts.",
    authors: [{ name: "rootpoi" }, { name: "ewlle" }],
    version: "1.0.0",
    category: "utility",
    tags: ["Commands", "Utility", "Notifications"],
    permissions: ["requests", "ui-actions"],
    start(ctx) {
        const saved = () => {
            const list = ctx.storage.get(KEY);
            return Array.isArray(list) ? list.filter(r => r && typeof r.text === "string" && Number.isFinite(r.time)) : [];
        };
        const remove = done => ctx.storage.set(KEY, saved().filter(r => !(r.time === done.time && r.text === done.text)));
        const fire = r => ctx.ui.toast(`Reminder: ${r.text}`);
        const schedule = r => {
            const delay = r.time - Date.now();
            if (delay <= 0) {
                fire(r);
                remove(r);
                return;
            }
            // Stopping the plugin cancels its timers
            setTimeout(() => schedule(r), Math.min(delay, MAX_DELAY));
        };

        // Ones that came due while Discord was closed show once now
        const now = Date.now();
        const list = saved();
        const due = list.filter(r => r.time <= now);
        due.forEach(fire);
        if (due.length) ctx.storage.set(KEY, list.filter(r => r.time > now));
        list.filter(r => r.time > now).forEach(schedule);

        ctx.http.onRequest({ method: "POST", path: "/channels/:id/messages" }, request => {
            const content = request.body?.content;
            if (typeof content !== "string") return;
            const command = COMMAND.exec(content.trim());
            if (!command) return;
            const held = { ...request, body: { ...request.body, content: "" } };
            const form = FORM.exec((command[1] || "").trim());
            if (!form) {
                ctx.ui.toast("Write it as /remindme 10 m what to remember. Units: m, h or d");
                return held;
            }
            const amount = Number(form[1]);
            const unit = UNITS[form[2][0].toLowerCase()];
            const text = form[3].trim();
            const time = Date.now() + amount * unit.ms;
            if (amount <= 0) {
                ctx.ui.toast("Give a positive amount of time");
                return held;
            }
            if (!Number.isSafeInteger(time) || time > 8.64e15) {
                ctx.ui.toast("That's too far in the future");
                return held;
            }
            const reminder = { text, time, channelId: request.path.split("/")[2] };
            ctx.storage.set(KEY, [...saved(), reminder]);
            schedule(reminder);
            ctx.ui.toast(`I'll remind you about "${text}" in ${amount} ${amount === 1 ? unit.one : unit.many}`);
            return held;
        });
    },
    stop() {}
});
