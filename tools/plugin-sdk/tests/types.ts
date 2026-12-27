import { definePlugin } from "@endcord/api";

export default definePlugin({
    name: "Types test",
    description: "Compile-time SDK checks",
    authors: [],
    settings: {
        enabled: { type: "boolean", default: false, description: "Enabled" },
        mode: { type: "select", default: "one", description: "Mode", options: [{ label: "One", value: "one" }, { label: "Two", value: "two" }] }
    },
    start(ctx) {
        const enabled: boolean = ctx.settings.enabled;
        const mode: "one" | "two" = ctx.settings.mode;
        console.debug(enabled, mode);
        ctx.onSettingsChange((key, value) => {
            if (key === "enabled") {
                const next: boolean = value;
                console.log(next);
            } else {
                const next: "one" | "two" = value;
                console.log(next);
            }
        });
        ctx.commands.register({
            name: "types-test",
            description: "Test typed command parameters",
            options: [
                { name: "count", type: "number", description: "Count", required: true },
                { name: "name", type: "string", description: "Name" }
            ],
            execute({ count, name }) {
                const total: number = count;
                const message: string | undefined = name;
                // @ts-expect-error count is a number, not a string
                const bad: string = count;
                // @ts-expect-error name is optional
                const required: string = name;
                return `${total} ${message}`;
            }
        });
        ctx.gateway.on("GUILD_ROLE_CREATE", ({ role, guild_id }) => console.log(role.id, guild_id));
        ctx.gateway.on("GUILD_MEMBERS_CHUNK", ({ members }) => console.log(members[0]?.roles?.[0]));
        ctx.gateway.on("SOME_FUTURE_EVENT", data => {
            // @ts-expect-error unknown events need narrowing
            console.log(data.id);
        });
        ctx.gateway.onSend("ATTACHMENT", data => ({ filename: data.filename.toLowerCase() }));
        // @ts-expect-error attachment names are strings
        ctx.gateway.onSend("ATTACHMENT", () => ({ filename: 1 }));
        // @ts-expect-error an invalid payload for a known event is not accepted by a fallback overload
        ctx.gateway.retype("MESSAGE_DELETE", { id: "1" });
        // @ts-expect-error a known event cannot be replaced with incompatible data
        ctx.gateway.intercept("MESSAGE_DELETE", () => ({ id: "1", channel_id: 2 }));
        const role = ctx.state.get("role", "1:2");
        console.log(role?.color);
        // @ts-expect-error roles do not carry a user name
        console.log(role?.username);
        // @ts-expect-error settings are read-only
        ctx.settings.enabled = true;
        ctx.net.fetch("https://example.com").then(async response => {
            const parsed = await response.json();
            // @ts-expect-error the server's JSON shape isn't known
            console.log(parsed.id);
            const typed = await response.json<{ id: string }>();
            console.log(typed.id);
        });
        ctx.ui.overrideUser("@me", { avatar_decoration_data: { asset: "example" }, premium_type: 1 });
        // @ts-expect-error not a local cosmetic override
        ctx.ui.overrideUser("@me", { email: "private@example.com" });
    }
});

definePlugin({
    name: "Invalid select",
    description: "Default must be one of the select choices",
    authors: [],
    settings: {
        // @ts-expect-error the default is not in options
        mode: { type: "select", default: "other", description: "Mode", options: [{ label: "One", value: "one" }] }
    },
    start() {}
});
