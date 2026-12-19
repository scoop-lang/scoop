// Optional Chromium measurements. Keep normal browser assertions separate from
// timings, and do not wrap rendering calls or take screenshots during sampling.
import assert from "node:assert/strict";

export async function measure(browser, url, screenshot, name) {
    const editor = name === "editor";
    const variants = editor ? ["raster"] : ["raster", "webgl2"];
    for (let iteration = 0; iteration < 5; ++iteration) {
        if (iteration % 2) variants.reverse();
        for (const renderer of variants) {
            const page = await browser.newPage({ viewport: { width: 900, height: 850 }, deviceScaleFactor: 2 });
            try {
                await page.goto(url);
                const cdp = await page.context().newCDPSession(page);
                for (const warm of [false, true]) {
                    const mounted = await page.evaluate(async ({ name, renderer }) => {
                        const area = document.createElement("canvas");
                        if (name === "gallery") area.style.height = "740px";
                        document.querySelector("canvas").replaceWith(area);
                        window.canvas = area;
                        window.startTime = performance.now();
                        const { default: run } = await import("/sub/" + name + ".web/app.mjs");
                        window.app = await run({ canvas, renderer, write(_, bytes) {
                            console.log(new TextDecoder().decode(bytes));
                        } });
                        if (typeof app === "number") throw Error("failed to mount");
                        return app.renderer;
                    }, { name, renderer });
                    if (!editor) assert.equal(mounted, renderer);
                    await page.waitForFunction(text => document.querySelector('[aria-label="' + text + '"]'),
                        editor ? "Display name" : "Search examples");
                    await screenshot(page);
                    const first = await page.evaluate(() => {
                        const ms = performance.now() - startTime;
                        for (let y = 10; y < 280; y += 2)
                            for (let x = 10; x < 480; x += 2)
                                if (pixel(x, y).some((v, i) => Math.abs(v - pixel(1, 1)[i]) > 60)) return ms;
                        throw Error("empty screenshot");
                    });
                    const data = { name, renderer, iteration, warm, first };
                    if (!editor && warm) {
                        data.scenes = await page.evaluate(async () => {
                            const tick = () => new Promise(requestAnimationFrame);
                            const press = async name => {
                                const button = Array.from(document.querySelectorAll('[role=button]')).find(e =>
                                    e.getAttribute("aria-label") === name && e.getBoundingClientRect().width);
                                if (!button) throw Error("missing " + name);
                                button.click();
                                for (let i = 0; i < 5; ++i) await tick();
                            };
                            async function sample(action) {
                                const frames = [];
                                const start = await tick();
                                let previous = start;
                                for (let i = 0; previous - start < 1100; ++i) {
                                    action(i);
                                    const now = await tick();
                                    frames.push(now - previous);
                                    previous = now;
                                }
                                return frames;
                            }
                            const scenes = {};
                            scenes.scroll = await sample(i => canvas.dispatchEvent(new WheelEvent("wheel", {
                                clientX: 210, clientY: 380, deltaY: i % 40 < 20 ? 40 : -40, cancelable: true,
                            })));
                            await press("Input");
                            canvas.focus();
                            await press("Focus the normal control");
                            for (let i = 0; i < 3; ++i) await tick();
                            const editor = document.activeElement;
                            if (editor.tagName !== "TEXTAREA") throw Error("input not focused");
                            const before = editor.value;
                            scenes.edit = await sample(() => editor.dispatchEvent(new InputEvent("beforeinput", {
                                inputType: "insertText", data: "a", bubbles: true, cancelable: true,
                            })));
                            if (editor.value === before) throw Error("unchanged input");
                            await press("Examples");
                            await press("GIF / Sprite");
                            scenes.animation = await sample(() => {});
                            await press("Examples");
                            await press("Liquid Glass");
                            scenes.glass = await sample(i => {
                                const label = i % 2 ? "Reset colors" : "Scroll colors";
                                document.querySelector('[aria-label="' + label + '"]').click();
                            });
                            await press("Examples");
                            return scenes;
                        });
                        const { usedSize, backingStorageSize } = await cdp.send("Runtime.getHeapUsage");
                        Object.assign(data, { usedSize, backingStorageSize });
                    }
                    assert.equal(await page.evaluate(() => { app.close(); return app.done; }), 0);
                    console.log(JSON.stringify(data));
                }
            } finally {
                await page.close();
            }
        }
    }
}
