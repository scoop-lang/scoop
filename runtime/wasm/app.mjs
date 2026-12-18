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

async function loadResources() {
    const list = await applicationBytes(new URL("./resources.json", import.meta.url));
    const names = JSON.parse(new TextDecoder().decode(list));
    return new Map(await Promise.all(names.map(async name => {
        const url = new URL("./" + encodeURIComponent(name), import.meta.url);
        return [name, new Uint8Array(await applicationBytes(url))];
    })));
}

export default async function run(options = {}) {
    const [compiled, native] = await Promise.all([
        applicationBytes(new URL("./app.wasm", import.meta.url)).then(bytes => WebAssembly.compile(bytes)),
        loadResources().then(scoopResources => createNative({ scoopResources })),
    ]);
    const base = native._memalign(fixedAlignment, fixedSize) >>> 0;
    if (base === 0) throw new RangeError("cannot allocate Scoop stack and static data");
    const scoop_memory = {
        memory: native.wasmMemory, base,
        memalign: native._memalign, free: native._free,
    };
    if (tableEntries !== null) {
        const table = native.wasmTable;
        scoop_memory.table = table;
        try {
            scoop_memory.table_base = tableEntries ? table.grow(tableEntries) : table.length;
        } catch (error) {
            native._free(base);
            throw new RangeError("cannot reserve Scoop function table entries", { cause: error });
        }
    }
    const imports = Object.create(null);
    for (const { module, name } of WebAssembly.Module.imports(compiled)) {
        if (module === "scoop_c") imports[name] = native["_" + name];
    }
    return runScoop(compiled, options, { scoop_memory, scoop_c: imports });
}
