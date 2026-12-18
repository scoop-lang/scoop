// Shared by the Node command and the isolated test runner.
import { statSync, readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";
import { join as joinPath } from "node:path";

function loadScoop(file) {
    if (statSync(file).isDirectory()) return pathToFileURL(joinPath(file, "app.mjs")).href;
    return new WebAssembly.Module(readFileSync(file));
}

async function runLoadedScoop(module, options) {
    if (typeof module === "string") return (await import(module)).default(options);
    return runScoop(module, options);
}
