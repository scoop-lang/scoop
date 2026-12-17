// The CLI embeds this module after host.mjs. The parent owns timeouts and
// the event stream. No output from test code is interpreted as an event.
import { appendFileSync, readFileSync, writeSync } from "node:fs";
import { join } from "node:path";
import { spawn } from "node:child_process";
import { constants } from "node:os";
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";

const directory = process.env.SCOOP_TEST_RUN_DIR;
const decoder = new TextDecoder("utf-8", { fatal: true });

function execute(module, display, key, position) {
    let started, end, complete = false;
    function testEvent(bytes) {
        const event = JSON.parse(decoder.decode(bytes));
        if (event.event === "begin" && event.case === key && !started) {
            started = process.hrtime.bigint();
        } else if (event.event === "end" && event.case === key && started && !end) {
            end = { ...event, duration_ns: Number(process.hrtime.bigint() - started) };
        } else if (event.event === "complete" && end && !complete) {
            complete = true;
        } else {
            throw new Error("unexpected test event");
        }
    }
    function write(fd, bytes) {
        if (process.env.SCOOP_TEST_NOCAPTURE) {
            let n = 0;
            while (n < bytes.length) {
                const count = writeSync(fd, bytes, n, bytes.length - n);
                if (!count) throw new Error("short write");
                n += count;
            }
        } else {
            const suffix = fd === 1 ? "stdout" : "stderr";
            appendFileSync(join(directory, position + "." + suffix), bytes);
        }
    }
    try {
        const status = runScoop(module, {
            argv: [display, "--scoop-test-cases", key], write, testEvent,
        });
        if (!complete || status !== Number(end.failures.length > 0))
            return { interruption: "test instance exited with status " + status };
        return end;
    } catch (error) {
        return { interruption: "Wasm GC test failed: " + error.message };
    }
}

function dispatch(job, processCase, timeout) {
    // Pass the already compiled module to a worker. A process has its own
    // engine and reads the same artifact. Each case creates just one instance.
    const { file, module, display, key, position } = job;
    const source = process.execArgv[process.execArgv.indexOf("--eval") + 1];
    const child = processCase
        ? spawn(process.execPath, [
            "--input-type=module", "--eval", source, "--", "--isolated", file, display, key, String(position)
        ], { stdio: ["ignore", "inherit", "inherit", "ipc"] })
        : new Worker(new URL("data:text/javascript;base64," + Buffer.from(source).toString("base64")),
            { workerData: { module, display, key, position }, execArgv: [] });
    return new Promise(resolve => {
        let result, interruption, timer;
        if (timeout) timer = setTimeout(() => {
            interruption = "test timed out after " + timeout + " ms";
            if (processCase) child.kill("SIGKILL");
            else child.terminate();
        }, timeout);
        child.once("message", event => { result = event; });
        child.once("error", error => { interruption = error.message; });
        child.once(processCase ? "close" : "exit", (code, signal) => {
            clearTimeout(timer);
            if (!result || code !== 0)
                interruption ??= "test host terminated: " + (signal ?? code);
            resolve({
                event: "end", case: key, duration_ns: 0, failures: [], ...result,
                interruption: interruption ?? result?.interruption,
                process: processCase ? { code, signal: signal ? constants.signals[signal] : null } : undefined,
            });
        });
    });
}

async function suite(file, display, keys) {
    const module = new WebAssembly.Module(readFileSync(file));
    const timeout = Number(process.env.SCOOP_TEST_TIMEOUT_MS ?? 0);
    if (!Number.isInteger(timeout) || timeout < 0 || timeout > 2147483647)
        throw new Error("invalid SCOOP_TEST_TIMEOUT_MS");
    const publish = event => appendFileSync(join(directory, "events.jsonl"), JSON.stringify(event) + "\n");
    for (const [position, selection] of keys.entries()) {
        const processCase = selection.startsWith("p");
        const key = processCase ? selection.slice(1) : selection;
        publish({ event: "begin", case: key });
        const end = await dispatch({ module, file, display, key, position }, processCase, timeout);
        publish(end);
        if (end.interruption || end.failures.length) process.exitCode = 1;
    }
    publish({ event: "complete" });
}

if (!isMainThread) {
    const { module, display, key, position } = workerData;
    parentPort.postMessage(execute(module, display, key, position));
} else if (process.argv[1] === "--isolated") {
    const [file, display, key, position] = process.argv.slice(2);
    process.send(execute(new WebAssembly.Module(readFileSync(file)), display, key, position));
    process.disconnect();
} else {
    const [file, display, ...keys] = process.argv.slice(1);
    try {
        await suite(file, display, keys);
    } catch (error) {
        console.error("Wasm GC test host failed:", error.message);
        process.exitCode = 125;
    }
}
