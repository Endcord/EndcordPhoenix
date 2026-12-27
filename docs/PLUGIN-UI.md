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
        enabled: { type: "boolean", default: false, description: "Enabled", page: "main" }
    },
    actions: {
        apply: { label: "Apply", page: "main", saves: true }
    },
    ui: {
        pages: [{
            id: "main",
            title: "Main",
            nodes: [
                { type: "heading", text: "Preferences" },
                { type: "notice", text: "Changes remain local." },
                { type: "card", title: "Options", nodes: [
                    { type: "setting", key: "enabled" },
                    { type: "button", key: "apply" }
                ] }
            ]
        }, {
            id: "help",
            title: "Help",
            nodes: [{ type: "code", text: "Example value" }]
        }]
    },
    start(ctx) {
        ctx.ui.onAction("apply", () => ctx.ui.toast("Applied"));
    }
});
```

- Heading, text, code, notice and badge nodes display plain text. Notice and badge use the existing warning and brand text colors. Code preserves line breaks, with no syntax highlighting or custom font.
- Card nodes group controls into the existing titled cards. Pages are tabs in the plugin-owned page.
- A setting node binds to a setting with the same page ID. The normal switch, select, numeric field, color, multiline and password controls work without a new setting API. Existing supported switch icons still work.
- Button nodes use a declared action on the same page; navigation actions can open another declared page. Callbacks do not run while the plugin is disabled. Save and discard keep their normal behavior, and unplaced actions remain in the page header.
- Every setting assigned to a declarative page must appear exactly once. Repeating a control, referencing a different page or using an unrecognized node rejects the layout.

A layout has at most 16 pages and 96 nodes, nesting up to five levels, and a 24 KiB metadata budget. Titles have a 96-byte limit, text and notices 1 KiB, and code 2 KiB. Multiline text is limited to 20 lines. Control characters (apart from tabs/newlines in multiline text) and bidirectional overrides are rejected.

Rich markdown, clickable links, remote images, avatars, mentions, slider gestures and arbitrary native icons are not supported. There is no arbitrary GPUI builder or memory patch API. The layout is validated before a plugin starts, uses reviewed source metadata and never contains runtime user data.
