// The CLI embeds this entry together with host.mjs so the runner and the
// compiler always agree on the module ABI, including in a relocated SDK.
import { readFileSync, writeSync } from "node:fs";

function writeStream(fd, bytes) {
    let offset = 0;
    while (offset < bytes.length) {
        const count = writeSync(fd, bytes, offset, bytes.length - offset);
        if (!count) throw new Error("short write");
        offset += count;
    }
}

try {
    const [file, ...argv] = process.argv.slice(1);
    const status = runScoop(readFileSync(file), { argv, write: writeStream });
    process.exitCode = status & 255;
} catch (error) {
    console.error("Wasm GC host failed:", error.message);
    process.exitCode = 125;
}
