# Plugin SDK

The runtime still loads one JavaScript module per plugin. The SDK is optional; it checks TypeScript against the same
API declaration (`types/endcord.d.ts`) and bundles static imports into one module for QuickJS. It adds no Node.js runtime
or extra dependencies to Discord.

From `tools/plugin-sdk/`:

```sh
npm ci --ignore-scripts
npm run check
npm test
npm run build -- examples/id-time.ts dist/id-time.js
```

Copy the resulting JS file into Endcord's `plugins/` directory, then open the Plugins page to review and enable it.
The SDK example uses `@endcord/api` for types and `definePlugin`, and `@endcord/utils` for snowflake timestamps. You can
split your code across TypeScript modules and point the build command at your own entry file. Keep the final plugin id
in its filename.

The builder rejects TypeScript errors before writing output. It does not grant capabilities or bypass source and
permission approval. Node-only libraries and browser DOM APIs are not part of QuickJS's plugin environment.
Existing single-file JavaScript plugins still work without this toolchain.

The CI smoke test also loads the compiled example in the real engine, executes its command against a stand-in client,
and verifies that stopping the plugin unregisters the command.
