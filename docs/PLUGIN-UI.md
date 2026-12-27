# Plugin pages

A plugin can lay out its own settings pages with static nodes. This uses the same verified Endcord page builders as the settings panel, not Discord's chat, profile or member-list UI. Pages are local and do not load remote content.

```ts
export default definePlugin({
    name: "Example",
    apiVersion: 2,
    permissions: ["ui-actions"],
    description: "A local settings panel",
    authors: [{ name: "Example" }],
    settings: {
        enabled: { type: "boolean", default: false, description: "Enabled", page: "main" },
        limit: { type: "number", default: 10, min: 0, max: 20, description: "Limit", page: "main" }
    },
    actions: {
        apply: { label: "Apply", page: "main", saves: true },
        status: { label: "Status", page: "main" }
    },
    ui: {
        pages: [{
            id: "main",
            title: "Main",
            nodes: [
                { type: "heading", text: "Preferences" },
                { type: "notice", text: "Changes remain local.", style: "success" },
                { type: "key-value", rows: [{ key: "Storage", value: "Local" }] },
                { type: "card", title: "Options", nodes: [
                    { type: "setting", key: "enabled" },
                    { type: "stepper", key: "limit", step: 5 },
                    { type: "button-group", label: "Actions", keys: ["apply", "status"] }
                ] }
            ]
        }, {
            id: "help",
            title: "Help",
            nodes: [
                { type: "list", ordered: true, items: ["Choose a limit", "Apply your changes"] },
                { type: "code", text: "Example value" }
            ]
        }]
    },
    start(ctx) {
        ctx.ui.onAction("apply", () => ctx.ui.toast("Applied"));
        ctx.ui.onAction("status", () => ctx.ui.toast(`Limit: ${ctx.settings.limit}`));
    }
});
```

- Heading, text, code, notice and badge nodes display plain text. Notice and badge support `info`, `success`, `warning` and `error` text colors, using the existing native tones. The defaults remain warning for notices and info for badges. Code preserves line breaks, with no syntax highlighting or custom font.
- List nodes display up to 16 plain text entries as bullets or numbers (`ordered: true`). Key-value nodes display up to 16 pairs in native text rows.
- Card nodes group controls into the existing titled cards. Pages are tabs in the plugin-owned page.
- A setting node binds to a setting with the same page ID. The normal switch, select, numeric field, color, multiline and password controls work without a new setting API. Existing supported switch icons still work.
- Stepper nodes bind to a nonsecret number with explicit minimum, maximum and default, all within -1,000,000 to 1,000,000. The step must be an integer from 1 to 1,000,000 and defaults to 1. The native buttons clamp at both ends; edits remain drafts until saved.
- Button nodes and button groups use declared actions on the same page. Groups contain two to four distinct keys. Navigation actions can open another declared page. Callbacks do not run while the plugin is disabled. Save and discard keep their normal behavior, and unplaced actions remain in the page header.
- Every setting assigned to a declarative page must appear exactly once. Repeating a control, referencing a different page or using an unrecognized node rejects the layout.

A layout has at most 16 pages and 96 nodes (expanded list rows, key-value rows and group buttons count toward the same budget), nesting up to five levels, and a 24 KiB metadata budget. Titles and key labels have a 96-byte limit, list entries 256 bytes, key values 512 bytes, text and notices 1 KiB, and code 2 KiB. Multiline text is limited to 20 lines. Control characters (apart from tabs/newlines in multiline text) and bidirectional overrides are rejected.

Rich markdown, clickable links, HTML, local or remote images, avatars, mentions, slider gestures and arbitrary native icons are not supported. There is no verified standalone image builder for Endcord pages. There is no arbitrary GPUI builder or memory patch API. The layout is validated before a plugin starts, uses reviewed source metadata and never contains runtime user data.
