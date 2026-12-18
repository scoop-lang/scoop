const code = new WebAssembly.Module(bytes);
const { memory, scoop_main } = new WebAssembly.Instance(code).exports;
const inputs = new DataView(memory.buffer);
for (const [count, increment, expected] of [[40n, 2n, 42], [70n, -8n, 62], [1n << 32n, 7n, 7]]) {
    inputs.setBigInt64(4096, count, true);
    inputs.setBigInt64(4104, increment, true);
    const result = scoop_main();
    if (result !== expected) {
        throw new Error("counter returned " + result + ", expected " + expected);
    }
}
