import { mkdir, writeFile } from "node:fs/promises";
import { dirname, extname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import ts from "typescript";

const config = fileURLToPath(new URL("tsconfig.json", import.meta.url));
const declarations = fileURLToPath(new URL("../../types/endcord.d.ts", import.meta.url));
const [entry, output] = process.argv.slice(2);
if (!entry || !output || ![".ts", ".mts"].includes(extname(entry)) || ![".js", ".mjs"].includes(extname(output))) {
    console.error("Usage: node build.mjs <plugin.ts> <plugin.js>");
    process.exit(1);
}

const format = errors => ts.formatDiagnosticsWithColorAndContext(errors, {
    getCanonicalFileName: path => path,
    getCurrentDirectory: () => process.cwd(),
    getNewLine: () => "\n"
});
const file = ts.readConfigFile(config, ts.sys.readFile);
const parsed = ts.parseJsonConfigFileContent(file.config ?? {}, ts.sys, dirname(config), {}, config);
const errors = [file.error, ...parsed.errors].filter(Boolean);
if (!errors.length) {
    const program = ts.createProgram([resolve(entry), declarations], parsed.options);
    errors.push(...ts.getPreEmitDiagnostics(program));
}
if (errors.length) {
    console.error(format(errors));
    process.exit(1);
}

const result = await build({
    entryPoints: [resolve(entry)],
    outfile: resolve(output),
    tsconfig: config,
    bundle: true,
    format: "esm",
    platform: "neutral",
    target: "es2020",
    write: false,
    metafile: true
});
if (Object.values(result.metafile.outputs).some(file => file.imports.length)) {
    throw new Error("Phoenix plugins must bundle all static imports into one module");
}
await mkdir(dirname(resolve(output)), { recursive: true });
await writeFile(output, result.outputFiles[0].contents);
