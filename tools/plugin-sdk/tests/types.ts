import { definePlugin } from "@endcord/api";

export default definePlugin({
    apiVersion: 2,
    name: "Types test",
    permissions: ["gateway-read", "gateway-write", "ui-actions", "state", "net", "users"],
    description: "Compile-time SDK checks",
    authors: [],
    settings: {
        enabled: { type: "boolean", default: false, description: "Enabled", page: "test" },
        limit: { type: "number", default: 2, min: 0, max: 10, description: "Limit", page: "test" },
        mode: { type: "select", default: "one", description: "Mode", options: [{ label: "One", value: "one" }, { label: "Two", value: "two" }] }
    },
    actions: { first: { label: "First", page: "test" }, second: { label: "Second", page: "test" } },
    ui: { pages: [{ id: "test", title: "Test", nodes: [
        { type: "card", title: "Controls", nodes: [{ type: "setting", key: "enabled" }] },
        { type: "notice", text: "Local content", style: "success" },
        { type: "list", ordered: true, items: ["One", "Two"] },
        { type: "key-value", rows: [{ key: "Scope", value: "Local" }] },
        { type: "stepper", key: "limit", step: 2 },
        { type: "button-group", label: "Actions", keys: ["first", "second"] }
    ] }] },
    start(ctx) {
        const image = ctx.media.decodeJpeg(new Uint8Array());
        ctx.media.encodeGif(ctx.media.fillRect(image, 0, 0, 1, 1, new Uint8Array([0, 0, 0, 255])));
        ctx.media.drawText(image, 0, 0, "test", 1, new Uint8Array([255, 255, 255, 255]));
        // @ts-expect-error a URL is not media bytes
        ctx.media.decodeWebp("https://example.com/image.webp");
        const enabled: boolean = ctx.settings.enabled;
        const mode: "one" | "two" = ctx.settings.mode;
        console.debug(enabled, mode);
        ctx.onSettingsChange((key, value) => {
            if (key === "enabled") {
                const next: boolean = value;
                console.log(next);
            } else if (key === "limit") {
                const next: number = value;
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
        const menu: (() => void) | null = ctx.ui.contextMenu("message", { label: "Local" }, message => console.log(message.id));
        menu?.();
        for (const surface of ["user", "channel", "guild", "server", "role", "image", "attachment", "activity", "picker"] as const) {
            const unavailable: null = ctx.ui.contextMenu(surface, { label: "Not available" }, target => {
                const neverCalled: never = target;
                console.log(neverCalled);
            });
            console.log(unavailable);
        }
        // @ts-expect-error unknown surfaces are not part of the API
        ctx.ui.contextMenu("other", { label: "Unknown" }, () => {});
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

definePlugin({
    name: "Invalid UI",
    description: "Only the supported static nodes are allowed",
    authors: [],
    ui: { pages: [{ id: "test", title: "Test", nodes: [
        // @ts-expect-error arbitrary remote images are not declarative UI nodes
        { type: "image", url: "https://example.com/image.png" },
        // @ts-expect-error notice styles are finite, not arbitrary CSS
        { type: "notice", text: "Notice", style: "purple" },
        // @ts-expect-error lists are plain strings only
        { type: "list", items: [{ type: "button", key: "bad" }] },
        // @ts-expect-error no executable handlers in metadata
        { type: "button-group", label: "Actions", keys: [() => {}] }
    ] }] },
    start() {}
});
