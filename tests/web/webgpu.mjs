import assert from "node:assert/strict";

// Exercise strict selection even on hosts without a WebGPU adapter.
export async function noAdapter(page) {
    const result = await page.evaluate(async () => {
        const { default: run } = await import("/sub/gallery.web/app.mjs");
        Object.defineProperty(navigator, "gpu", { value: { requestAdapter: async () => null } });
        const calls = [];
        canvas.getContext = type => calls.push(type);
        try {
            await run({ renderer: "webgpu", canvas });
        } catch (error) {
            return [error.message, calls];
        }
    });
    assert.deepEqual(result, ["WebGPU adapter unavailable", []]);
}

export async function observeWebGPU(page) {
    await page.evaluate(() => {
        if (!navigator.gpu) throw Error("WebGPU tests need a browser with navigator.gpu");
        window.gpuDraws = window.readbacks = 0;
        const submit = GPUQueue.prototype.submit;
        GPUQueue.prototype.submit = function (...args) {
            const result = submit.apply(this, args);
            ++gpuDraws;
            return result;
        };
        const copy = GPUCommandEncoder.prototype.copyTextureToBuffer;
        GPUCommandEncoder.prototype.copyTextureToBuffer = function (...args) {
            ++readbacks;
            return copy.apply(this, args);
        };
        const configure = GPUCanvasContext.prototype.configure;
        GPUCanvasContext.prototype.configure = function (descriptor) {
            window.lastDevice = descriptor.device;
            return configure.call(this, descriptor);
        };
    });
}

export async function webgpuLifetime(page) {
    await observeWebGPU(page);
    for (const idle of [true, false]) {
        await page.evaluate(async () => {
            const { default: run } = await import("/sub/gallery.web/app.mjs");
            window.gpuDraws = 0;
            window.app = await run({ renderer: "webgpu", canvas });
            if (app.renderer !== "webgpu") throw Error("renderer mismatch");
            window.outcome = app.done.then(() => "unexpected success", error => error.message);
        });
        await page.waitForFunction(() => gpuDraws > 0);
        const before = await page.evaluate(() => {
            canvas.style.width = canvas.clientWidth === 380 ? "420px" : "380px";
            return gpuDraws;
        });
        await page.waitForFunction(n => canvas.width === canvas.clientWidth * devicePixelRatio && gpuDraws > n, before);
        await page.evaluate(async idle => {
            window.lostDevice = lastDevice;
            if (idle) await lostDevice.queue.onSubmittedWorkDone();
            lostDevice.destroy();
        }, idle);
        await page.waitForFunction(() => !canvas.hasAttribute("tabindex"));
        const result = await page.evaluate(async () => {
            const failure = await outcome;
            if (canvas.hasAttribute("tabindex")) throw Error("incomplete detach after device loss");
            const { default: run } = await import("/sub/gallery.web/app.mjs");
            const remount = await run({ renderer: "webgpu", canvas });
            if (lostDevice === lastDevice) throw Error("device reused after loss");
            const closed = lastDevice.lost;
            remount.close();
            remount.close();
            return [failure, remount.renderer, await remount.done, (await closed).reason, framesSeen, readbacks];
        });
        assert.match(result[0], /WebGPU device lost/);
        assert.deepEqual(result.slice(1), ["webgpu", 0, "destroyed", 0, 0]);
    }
}
