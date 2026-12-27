# Plugin SDK

The runtime still loads one JavaScript module per plugin. The SDK is optional; it checks TypeScript against the same
API declaration (`types/endcord.d.ts`) and bundles static imports into one module for QuickJS. It adds no Node.js runtime
or extra dependencies to Discord.

From `tools/plugin-sdk/`:

```sh
npm ci --ignore-scripts
npm run check
npm test
npm run build
```

Both examples are built into `dist/`. To build a single plugin, use `npm run build -- my-plugin.ts dist/my-plugin.js`.
Copy the resulting JS file into Endcord's `plugins/` directory, then open the Plugins page to review and enable it.
The ID Time example uses `@endcord/api` for types and `definePlugin`, and `@endcord/utils` for snowflake timestamps. You can
split your code across TypeScript modules and point the build command at your own entry file. Keep the final plugin id
in its filename.

The builder rejects TypeScript errors, missing default exports or their required name/description/start fields, and
imports left in the bundle before writing output. Command arguments follow the declared option types, settings values
follow their schemas, and unknown gateway events and network JSON need narrowing. `console.log` and the other supported
console methods use the plugin log. The build does not grant capabilities or bypass source and permission approval. Node-only libraries and browser DOM APIs are not part of QuickJS's plugin environment.
Existing single-file JavaScript plugins still work without this toolchain.

`examples/channel-count.ts` uses the observed state API, paginates results with a fixed limit, and reports a local toast
instead of sending a chat message. The CI smoke tests load both compiled examples in the real engine against a
stand-in client, execute their commands, exercise state and settings updates, and verify that stopping a plugin
unregisters its command. `tests/types.ts` contains compile-time regression checks for the SDK declarations.

Use `apiVersion: 2` for new plugins. Declare `gateway-read` for observation, `gateway-write` for intercepts,
and `ui-actions` for commands and other interactive client features. Version 1 remains compatible with its
legacy capabilities. Version 2 refuses the combined `gateway` permission.

Plugin-owned settings layouts use `ui.pages` with validated text, cards and bound controls. See
[PLUGIN-UI.md](PLUGIN-UI.md); the Channel Count example uses the new layout. No arbitrary elements, URLs,
HTML or JavaScript callbacks can appear in the node metadata.

The `ctx.media` declarations cover static PNG/JPEG/WebP/GIF decoding, PNG/GIF encoding, and bounded RGBA
rectangle and ASCII bitmap text drawing. Operations copy buffers, enforce size and per-turn budgets, and
never read a file or fetch a URL. See the ImageProbe plugin for format detection.
