import { definePlugin } from "@endcord/api";
import { snowflakeTime } from "@endcord/utils";

export default definePlugin({
    apiVersion: 2,
    name: "ID Time",
    description: "Shows when a Discord snowflake was created.",
    authors: [{ name: "Endcord" }],
    settings: {
        relative: { type: "boolean", default: false, description: "Use a relative Discord timestamp" }
    },
    permissions: ["ui-actions"],
    start(ctx) {
        ctx.commands.register({
            name: "idtime",
            description: "Shows when an ID was created",
            options: [{ name: "id", type: "string", description: "Discord snowflake", required: true }],
            execute({ id }) {
                const time = typeof id === "string" ? snowflakeTime(id) : undefined;
                if (time === undefined) {
                    ctx.ui.toast("Invalid Discord ID");
                    return "";
                }
                return `<t:${Math.floor(time / 1000)}:${ctx.settings.relative ? "R" : "F"}>`;
            }
        });
    }
});
