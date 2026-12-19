// Shared by the browser and CLI. Each call owns one instance for its lifetime.
// argv includes the displayed module name. Byte arguments are decoded by core.
export function runScoop(module, options, imports, events) {
    const compiled = module instanceof WebAssembly.Module ? module : new WebAssembly.Module(module);
    const host = prepareScoop(options, imports, events);
    return host.start(new WebAssembly.Instance(compiled, host.imports));
}

export async function runScoopAsync(module, options, imports, events) {
    const compiled = module instanceof WebAssembly.Module ? module : await WebAssembly.compile(module);
    const host = prepareScoop(options, imports, events);
    return host.start(await WebAssembly.instantiate(compiled, host.imports));
}

function prepareScoop({
    argv = ["app.wasm"], write, flush, testEvent,
} = {}, imports = {}, events) {
    const termination = {};
    let memory, exitCode;
    const argument = index => {
        if ((index >>> 0) >= argv.length) throw new RangeError("invalid argument index");
        const value = argv[index];
        return value instanceof Uint8Array ? value : new TextEncoder().encode(value);
    };
    const view = (ptr, size) => {
        // Reacquire the buffer after any memory.grow. The constructor checks
        // the range without wrapping the sum of the two unsigned operands.
        return new Uint8Array(memory.buffer, ptr >>> 0, size >>> 0);
    };
    const stream = fd => {
        if (fd !== 1 && fd !== 2) throw new RangeError("invalid output stream");
        return fd;
    };
    const scoop_host = {
        arg_count() {
            if (argv.length > 0x7fffffff) throw new RangeError("too many arguments");
            return argv.length;
        },
        arg_size(index) {
            const length = argument(index).length;
            if (length > 0xffffffff) throw new RangeError("argument too long");
            return length;
        },
        arg_read(index, ptr, size) {
            const bytes = argument(index);
            if (bytes.length !== (size >>> 0)) throw new RangeError("argument size changed");
            view(ptr, size).set(bytes);
        },
        write(fd, ptr, size) { write(stream(fd), view(ptr, size)); },
        flush(fd) { flush?.(stream(fd)); },
        exit(code) {
            exitCode = code;
            throw termination;
        },
    };
    if (testEvent) scoop_host.test_event = (ptr, size) => testEvent(view(ptr, size));
    // An event and the initial call share the same private exit sentinel.
    const invoke = fn => {
        try {
            return fn();
        } catch (error) {
            if (error !== termination) throw error;
            if (events) events.exitCode = exitCode;
            return exitCode;
        }
    };
    return {
        imports: { scoop_host, ...imports },
        start(instance) {
            memory = instance.exports.memory;
            if (events) events.invoke = invoke;
            return invoke(instance.exports.scoop_main);
        },
    };
}
