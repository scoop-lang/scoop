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

async function requestDevice(canvas) {
    if (!canvas || !globalThis.navigator?.gpu) throw new Error("WebGPU requires a canvas and navigator.gpu");
    const adapter = await navigator.gpu.requestAdapter();
    if (!adapter) throw new Error("WebGPU adapter unavailable");
    return adapter.requestDevice();
}

async function releaseDevice(events, device) {
    try {
        await events.gpuRetirement;
    } finally {
        device.destroy();
    }
}

export default async function run(options = {}) {
    const { canvas, renderer = "raster" } = options;
    if (!["raster", "webgl2", "webgpu", "auto"].includes(renderer))
        throw new TypeError("renderer must be raster, webgl2, webgpu or auto");
    const events = { canvas, renderer, activeRenderer: null };
    const pending = renderer === "webgpu" ? requestDevice(canvas) : null;
    let mounted = false;
    try {
        const [compiled, native, device] = await Promise.all([
            applicationBytes(new URL("./app.wasm", import.meta.url)).then(bytes => WebAssembly.compile(bytes)),
            loadResources().then(scoopResources => createNative({ scoopResources, scoopWindow: events })),
            pending,
        ]);
        if (device) {
            if (!events.webgpuSupported) throw new Error("Application built without WebGPU support");
            events.gpuDevice = device;
            const fail = error => {
                events.gpuError ??= error;
                events.fail?.(events.gpuError);
            };
            device.lost.then(info => fail(new Error("WebGPU device lost: " + info.message)));
            device.addEventListener("uncapturederror", event => fail(new Error(event.error.message)));
        }
        const result = await start(compiled, native, options, events);
        mounted = typeof result !== "number";
        return result;
    } finally {
        // A failed module load can precede device creation.
        if (pending && !mounted) {
            const device = await pending.catch(() => null);
            if (device) await releaseDevice(events, device);
        }
    }
}

async function start(compiled, native, options, events) {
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
    const release = () => native._free(base);
    let code;
    try {
        code = await runScoopAsync(compiled, options, { scoop_memory, scoop_c: imports }, events);
    } catch (error) {
        try { events.detach?.(); } finally { release(); }
        throw error;
    }
    if (events.gpuError) {
        try { events.detach?.(); } finally { release(); }
        throw events.gpuError;
    }
    if (!events.retire || code !== 0 || events.exitCode !== undefined) {
        try { events.detach?.(); } finally { release(); }
        return code;
    }
    return mountedApplication(events, release);
}

// DOM listeners installed by the window Cone enqueue their first event after
// main returns. The host owns termination, including close during dispatch.
function mountedApplication(events, release) {
    let depth = 0, closing = false, failure;
    let resolve, reject;
    const done = new Promise((ok, fail) => { resolve = ok; reject = fail; });
    let lastRenderer;
    const handle = {
        done, close: () => close(),
        get renderer() { return events ? events.activeRenderer : lastRenderer; },
    };
    const languageError = () => Object.assign(new Error("unhandled Scoop window callback"), {
        name: "ScoopError",
    });
    function close() {
        if (!closing) {
            closing = true;
            try { events.detach(); } catch (error) { failure ??= error; }
        }
        if (depth !== 0 || !release) return;
        const free = release;
        release = undefined;
        try {
            // An interrupted Wasm activation cannot be re-entered safely.
            if (events.exitCode === undefined && !failure && !events.invoke(events.retire)
                && events.exitCode === undefined) failure = languageError();
        } catch (error) {
            failure = error;
        } finally {
            try { free(); } catch (error) { failure ??= error; }
        }
        const closingEvents = events;
        lastRenderer = events.activeRenderer;
        events = undefined;
        const finish = () => {
            const error = failure ?? closingEvents.gpuError;
            if (error) reject(error);
            else resolve(closingEvents.exitCode ?? 0);
        };
        const device = closingEvents.gpuDevice;
        if (!device) {
            finish();
            return;
        }
        // Pending Graphite transfer buffers may still have mapAsync callbacks.
        // Let them finish before destroying the device, without blocking close().
        closingEvents.fail = undefined;
        releaseDevice(closingEvents, device).then(finish, error => reject(failure ?? error));
    }
    if (events.gpuDevice) events.fail = error => { failure ??= error; close(); };
    events.deliver = fn => {
        if (closing) return;
        depth++;
        try {
            const status = events.invoke(fn);
            if (events.exitCode !== undefined || status !== 1) close();
        } catch (error) {
            failure = error;
            close();
        } finally {
            if (--depth === 0 && closing) close();
        }
    };
    return handle;
}
