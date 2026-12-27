import { mkdir, writeFile } from "node:fs/promises";
import { dirname, extname, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "esbuild";
import ts from "typescript";

const root = fileURLToPath(new URL(".", import.meta.url));
const config = resolve(root, "tsconfig.json");
const declarations = resolve(root, "../../types/endcord.d.ts");
const format = errors => ts.formatDiagnosticsWithColorAndContext(errors, {
    getCanonicalFileName: path => path,
    getCurrentDirectory: () => process.cwd(),
    getNewLine: () => "\n"
});

function check(entry) {
    const file = ts.readConfigFile(config, ts.sys.readFile);
    const parsed = ts.parseJsonConfigFileContent(file.config ?? {}, ts.sys, root, {}, config);
    const errors = [file.error, ...parsed.errors].filter(Boolean);
    if (errors.length) throw new Error(format(errors));

    const program = ts.createProgram([entry, declarations], parsed.options);
    const diagnostics = ts.getPreEmitDiagnostics(program);
    if (diagnostics.length) throw new Error(format(diagnostics));

    const source = program.getSourceFile(entry);
    const checker = program.getTypeChecker();
    const module = source && checker.getSymbolAtLocation(source);
    const exported = module && checker.getExportsOfModule(module).find(symbol => symbol.name === "default");
    if (!exported) throw new Error(`${entry} needs a default plugin export`);
    const definition = checker.getTypeOfSymbolAtLocation(exported, source);
    const field = name => {
        const symbol = checker.getPropertyOfType(definition, name);
        return symbol && checker.getTypeOfSymbolAtLocation(symbol, source);
    };
    for (const name of ["name", "description"]) {
        const type = field(name);
        if (!type || !checker.isTypeAssignableTo(type, checker.getStringType())) {
            throw new Error(`The default plugin export needs a string ${name}`);
        }
    }
    if (!field("start")?.getCallSignatures().length) throw new Error("The default plugin export needs start(ctx)");
}

function hasDynamicImport(source) {
    const visit = node => (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) || ts.forEachChild(node, visit);
    return visit(ts.createSourceFile("plugin.js", source, ts.ScriptTarget.ESNext, true, ts.ScriptKind.JS));
}

async function bundle(entry, output) {
    entry = resolve(entry);
    output = resolve(output);
    if (![".ts", ".mts"].includes(extname(entry)) || ![".js", ".mjs"].includes(extname(output))) {
        throw new Error("Usage: node build.mjs <plugin.ts> <plugin.js>");
    }
    check(entry);
    const result = await build({
        entryPoints: [entry],
        outfile: output,
        tsconfig: config,
        bundle: true,
        format: "esm",
        platform: "neutral",
        target: "es2020",
        write: false,
        metafile: true,
        logLevel: "silent"
    });
    if (result.outputFiles.length !== 1 || Object.values(result.metafile.outputs).some(file => file.imports.length)) {
        throw new Error("Phoenix plugins must bundle all static imports into one module");
    }
    if (hasDynamicImport(result.outputFiles[0].text)) throw new Error("Phoenix plugins cannot import modules at runtime");
    await mkdir(dirname(output), { recursive: true });
    await writeFile(output, result.outputFiles[0].contents);
}

try {
    const args = process.argv.slice(2);
    if (!args.length) {
        for (const example of ["id-time", "channel-count"]) {
            await bundle(resolve(root, `examples/${example}.ts`), resolve(root, `dist/${example}.js`));
        }
    } else if (args.length === 2) await bundle(...args);
    else throw new Error("Usage: node build.mjs <plugin.ts> <plugin.js>");
} catch (error) {
    console.error(error.message);
    process.exitCode = 1;
}
