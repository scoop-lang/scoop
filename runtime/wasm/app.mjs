// Bundled after host.mjs. Each invocation owns both instances.
import createNative from "./native.mjs";

async function applicationBytes(url) {
    if (url.protocol === "file:") {
        const { readFile } = await import("node:fs/promises");
        return readFile(url);
    }
    const response = await fetch(url);
    if (!response.ok) throw new Error("cannot load " + url + " (" + response.status + ")");
    return response.arrayBuffer();
}

export default async function run(options = {}) {
    const [compiled, native] = await Promise.all([
        applicationBytes(new URL("./app.wasm", import.meta.url)).then(bytes => WebAssembly.compile(bytes)),
        createNative(),
    ]);
    const imports = Object.create(null);
    for (const { module, name } of WebAssembly.Module.imports(compiled)) {
        if (module === "scoop_c") imports[name] = native["_" + name];
    }
    return runScoop(compiled, options, imports);
}
