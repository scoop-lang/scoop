// Run the built applications at a non-root URL with real Wasm GC, EH and C imports.
import assert from "node:assert/strict";
import { noAdapter, webgpuLifetime } from "./webgpu.mjs";
import { galleryTests } from "./gallery.mjs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { basename, join } from "node:path";
import { chromium, firefox, webkit } from "playwright";

const [engine, root, ...selected] = process.argv.slice(2);
const mime = { wasm: "application/wasm", mjs: "text/javascript", json: "application/json" };
const server = createServer(async ({ url }, response) => {
    const { pathname } = new URL(url, "http://localhost");
    if (pathname === "/") {
        response.writeHead(200, { "content-type": "text/html; charset=utf-8" });
        response.end('<!doctype html><title>Scoop</title><link rel="icon" href="data:,">' +
            '<style>canvas{display:block;width:500px;height:300px}</style><canvas></canvas><canvas></canvas>');
        return;
    }
    if (pathname === "/sub/gallery.html") {
        try {
            const body = await readFile(join(root, "gallery.html"));
            response.writeHead(200, { "content-type": "text/html; charset=utf-8" });
            response.end(body);
        } catch {
            response.writeHead(404).end();
        }
        return;
    }
    const match = /^\/sub\/([a-z]+\.web)\/([^/]+)$/.exec(pathname);
    if (match) {
        const name = decodeURIComponent(match[2]);
        if (name === basename(name) && !name.includes("\\")) {
            try {
                const bytes = await readFile(join(root, match[1], name));
                response.writeHead(200, { "content-type": mime[name.split(".").pop()] || "application/octet-stream" });
                response.end(bytes);
                return;
            } catch (error) {
                if (error.code !== "ENOENT") console.error(error);
            }
        }
    }
    response.writeHead(404);
    response.end();
});

async function open(page, url) {
    await page.goto(url);
    await page.evaluate(() => {
        window.canvas = document.querySelector("canvas");
        window.framesSeen = 0;
        const submit = CanvasRenderingContext2D.prototype.putImageData;
        CanvasRenderingContext2D.prototype.putImageData = function (...args) {
            const result = submit.apply(this, args);
            if (this.canvas === canvas) ++framesSeen;
            return result;
        };
        window.start = async (name, target = canvas, renderer) => {
            const { default: run } = await import("/sub/" + name + ".web/app.mjs");
            const instance = await run({
                canvas: target, renderer, write(fd, bytes) { console.log(fd, new TextDecoder().decode(bytes)); },
            });
            if (typeof instance === "number") throw Error("unexpected exit " + instance);
            instance.done.catch(error => console.error(error.stack));
            return instance;
        };
        window.blue = (x, y, target = canvas) => {
            const { data } = target.getContext("2d").getImageData(x * devicePixelRatio, y * devicePixelRatio, 1, 1);
            return data[2] - data[0] > 80;
        };
    });
}

async function mount(page, name, renderer) {
    await page.evaluate(async ([name, renderer]) => { window.app = await start(name, canvas, renderer); }, [name, renderer]);
    await page.waitForFunction(() => framesSeen > 0 || window.gpuDraws > 0);
    assert.equal(await page.evaluate(() => app.renderer), renderer || "raster");
}

async function close(page) {
    assert.equal(await page.evaluate(() => {
        app.close();
        app.close();
        return app.done;
    }), 0);
    assert.equal(await page.locator("textarea,[role],canvas[tabindex]").count(), 0);
}

async function quiet(page) {
    // An idle UI should produce no more paints while the page still receives RAF.
    await page.evaluate(async () => {
        const before = framesSeen + (window.gpuDraws || 0);
        for (let i = 0; i < 8; ++i) await new Promise(requestAnimationFrame);
        if (framesSeen + (window.gpuDraws || 0) !== before) throw Error("unexpected redraw while idle");
    });
}

async function externalRedraw(page, renderer) {
    if (renderer === "webgl2" && !await probeWebGL(page)) return;
    await page.evaluate(async renderer => {
        const { default: run } = await import("/sub/lifecycle.web/app.mjs");
        window.paints = 0;
        window.app = await run({
            renderer, canvas, argv: ["redraw"],
            write(fd, bytes) {
                if (new TextDecoder().decode(bytes).includes("paint")) ++paints;
            },
        });
    }, renderer);
    await page.waitForFunction(() => paints >= 2);
    await quiet(page);
    // Request one native redraw without going through Surface.requestFrame.
    await page.evaluate(() => canvas.dispatchEvent(new KeyboardEvent("keydown", {
        code: "KeyA", key: "a", bubbles: true, cancelable: true,
    })));
    await page.waitForFunction(() => paints > 2);
    await quiet(page);
    assert.equal(await page.evaluate(() => paints), 3);
    await close(page);
}

async function counter(page) {
    await mount(page, "custom");
    await page.waitForFunction(() => blue(225, 150) && !blue(184, 224));
    await page.evaluate(async () => {
        window.otherCanvas = document.querySelectorAll("canvas")[1];
        window.other = await start("custom", otherCanvas);
    });
    await page.waitForFunction(() => blue(225, 150, otherCanvas));
    if (engine === "chromium" && await page.evaluate(() => devicePixelRatio === 1)) {
        const session = await page.context().newCDPSession(page);
        await session.send("Emulation.setDeviceMetricsOverride", {
            width: 1000, height: 850, deviceScaleFactor: 1.5, mobile: false,
        });
        await page.mouse.move(233, 155);
        await page.waitForFunction(() => canvas.width === 750 && blue(225, 150));
    }
    await page.mouse.click(240, 155);
    await page.waitForFunction(() => blue(184, 224) && !blue(196, 224));
    const apple = await page.evaluate(() => /Mac|iPhone|iPad/.test(navigator.platform));
    await page.keyboard.press(apple ? "Meta+i" : "Control+i");
    await page.waitForFunction(() => blue(196, 224));
    assert.equal(await page.evaluate(() => blue(184, 224, otherCanvas)), false);
    assert.equal(await page.evaluate(() => { other.close(); return other.done; }), 0);
    await page.evaluate(() => {
        canvas.style.width = "510px";
        canvas.style.width = "560px";
        canvas.style.height = "340px";
    });
    await page.waitForFunction(() => canvas.width === 560 * devicePixelRatio &&
        canvas.height === 340 * devicePixelRatio && blue(226, 244));
    await page.evaluate(() => { canvas.style.display = "none"; });
    await page.waitForFunction(() => !canvas.width && !canvas.height);
    await quiet(page);
    await page.evaluate(() => {
        canvas.style.display = "block";
        canvas.style.width = "560.125px";
    });
    await page.waitForFunction(() => canvas.width === Math.ceil(560.125 * devicePixelRatio) && blue(226, 244));
    await page.mouse.click(287, 166);
    await page.waitForFunction(() => blue(238, 244));
    await page.waitForFunction(() => {
        if (window.lastFrame !== framesSeen) {
            window.lastFrame = framesSeen;
            window.lastChange = performance.now();
        }
        return performance.now() - window.lastChange > 250;
    });
    await quiet(page);
    await close(page);
    await page.evaluate(() => {
        canvas.style.width = canvas.style.height = "";
        canvas.dispatchEvent(new KeyboardEvent("keydown", { key: "i", ctrlKey: true }));
    });
    await quiet(page);
    await page.evaluate(() => { window.framesSeen = 0; });
    await mount(page, "custom");
    assert.equal(await page.evaluate(() => blue(184, 224)), false);
    await close(page);
}

async function lifecycle(page) {
    // A valid, ignored custom section crosses Chromium's main-thread limit
    // for synchronous instantiation without checking in a multi-MiB fixture.
    await page.route("**/lifecycle.web/app.wasm", async route => {
        const response = await route.fetch();
        const header = Buffer.from([0, 0x80, 0x80, 0x80, 4]); // id 0, ULEB128(8 MiB)
        const section = Buffer.alloc(8 * 1024 * 1024); // empty name, zero-filled payload
        await route.fulfill({ response, body: Buffer.concat([await response.body(), header, section]) });
    }, { times: 1 });
    const failed = await page.evaluate(async () => {
        const { default: run } = await import("/sub/lifecycle.web/app.mjs");
        let error = "";
        const code = await run({ argv: ["normal"], write(fd, bytes) {
            if (fd === 2) error += new TextDecoder().decode(bytes);
        } });
        return { code, error };
    });
    assert.notEqual(failed.code, 0);
    assert.match(failed.error, /WindowException/);
    for (const mode of ["normal", "failure", "exit", "host", "key", "close"]) {
        const { text, errors, result } = await page.evaluate(async mode => {
            const { default: run } = await import("/sub/lifecycle.web/app.mjs");
            let text = "", errors = "", app;
            app = await run({
                argv: [mode], canvas, write(fd, bytes) {
                    const value = new TextDecoder().decode(bytes);
                    if (fd === 2) errors += value;
                    else text += value;
                    if (text.includes("paint")) {
                        if (mode === "host") throw new Error("write failed");
                        if (mode === "close") app.close();
                    }
                },
            });
            const outcome = app.done.then(code => ({ code }), e => ({ exception: e.name, message: e.message }));
            if (mode === "key") canvas.dispatchEvent(new KeyboardEvent("keydown", { key: "q", code: "KeyQ" }));
            if (mode === "normal") {
                for (let i = 0; i < 60 && (!text.includes("timer") || text.split("paint").length < 3); ++i)
                    await new Promise(requestAnimationFrame);
                app.close();
            }
            const result = await Promise.race([outcome, new Promise((_, reject) =>
                setTimeout(() => reject(Error("window did not close: " + mode)), 10000))]);
            app.close();
            return { text, errors, result };
        }, mode);
        assert.match(text, /^main\nconnected\nposted\n/);
        if (mode === "failure" || mode === "key") {
            assert.equal(result.exception, "ScoopError");
            assert.equal(errors.split("IllegalStateException").length, 2);
        } else {
            assert.equal(errors, "");
            if (mode === "host") assert.deepEqual(result, { exception: "Error", message: "write failed" });
            else assert.equal(result.code, mode === "exit" ? 23 : 0);
        }
        if (mode !== "host" && mode !== "exit") assert.match(text, /closing\ndestroyed\nexiting\n$/);
        if (mode === "normal") {
            assert.equal(text.split("paint").length, 3);
            assert.equal(text.split("timer").length, 2);
        }
        if (mode === "close") assert.equal(text.split("paint").length, 2);
        await quiet(page);
    }
}

async function pointer(page, name, options = {}) {
    const box = await page.locator('[aria-label="' + name + '"]').first().boundingBox();
    await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2, options);
}

async function state(page, renderer) {
    await mount(page, "state", renderer);
    const counters = expected => page.waitForFunction(list => {
        const actual = Array.from(document.querySelectorAll('[role=button][aria-label^="Counter "]'),
            node => node.getAttribute("aria-label").slice(8));
        return JSON.stringify(actual) === JSON.stringify(list);
    }, expected);
    await counters(["1: 0", "2: 0"]);
    const first = await page.getByRole("button", { name: "Counter 1: 0" }).elementHandle();
    await pointer(page, "Counter 1: 0");
    await counters(["1: 1", "2: 0"]);
    if (renderer === "webgl2") {
        await restore(page);
        await counters(["1: 1", "2: 0"]);
    }
    await page.getByRole("button", { name: "Add" }).evaluate(el => el.click());
    await counters(["1: 1", "2: 0", "3: 0"]);
    await page.getByRole("button", { name: "Reverse" }).focus();
    await page.keyboard.press("Enter");
    await counters(["3: 0", "2: 0", "1: 1"]);
    assert.ok(await first.evaluate(el => el === document.querySelector('[aria-label="Counter 1: 1"]')));
    const removed = await page.getByRole("button", { name: "Counter 3: 0" }).elementHandle();
    await pointer(page, "Remove");
    await counters(["2: 0", "1: 1"]);
    assert.equal(await removed.evaluate(el => el.isConnected), false);
    await close(page);
}

// Inspect the engine's accessibility tree as well as the DOM. Switching
// between the semantic textbox and the native editor must expose one field.
async function editorTree(page, { focused, checked, value }) {
    if (engine !== "chromium") return;
    const session = await page.context().newCDPSession(page);
    try {
        const { nodes } = await session.send("Accessibility.getFullAXTree");
        const control = (role, name) => {
            const matches = nodes.filter(n => !n.ignored && n.role.value === role && n.name?.value === name);
            assert.equal(matches.length, 1, name);
            return matches[0];
        };
        const entry = control("textbox", "Display name");
        const check = control("checkbox", "Receive updates");
        control("button", "Save");
        const property = (node, name) => node.properties.find(p => p.name === name)?.value.value;
        assert.equal(property(check, "checked"), String(checked));
        assert.equal(property(focused === "textbox" ? entry : check, "focused"), true);
        if (value !== undefined) assert.equal(entry.value.value, value);
    } finally {
        await session.detach();
    }
}

async function editor(page, renderer) {
    // Failure during preloading must leave the host canvas reusable.
    const font = "**/Roboto-Regular.ttf";
    await page.route(font, route => route.fulfill({ status: 404, body: "" }));
    await assert.rejects(page.evaluate(async () => { await start("editor"); }), /404/);
    await page.unroute(font);
    assert.equal(await page.locator("canvas[tabindex]").count(), 0);
    await mount(page, "editor", renderer);

    const text = page.locator("textarea");
    const check = page.getByRole("checkbox", { name: "Receive updates" });
    assert.equal(await check.getAttribute("aria-checked"), "true");
    // Scoop and the UA must not both advance focus on the same Tab.
    await page.locator("canvas").first().focus();
    await page.keyboard.press("Tab");
    await page.waitForFunction(() => document.activeElement.tagName === "TEXTAREA");
    await page.keyboard.press("Tab");
    await page.waitForFunction(() => document.activeElement.getAttribute("role") === "checkbox");
    await page.keyboard.press("Space");
    await page.waitForFunction(() => document.querySelector('[role=checkbox]').getAttribute("aria-checked") === "false");
    await check.evaluate(el => el.click());
    await page.waitForFunction(() => document.querySelector('[role=checkbox]').getAttribute("aria-checked") === "true");
    await pointer(page, "Display name");
    await page.waitForFunction(() => {
        const el = document.activeElement;
        return el.tagName === "TEXTAREA" && el.value === "Alex" && el.getBoundingClientRect().top > 60;
    });
    assert.equal(await text.getAttribute("aria-label"), "Display name");
    const box = await page.locator('[role="textbox"]').boundingBox();
    const y = box.y + box.height / 2;
    await page.mouse.move(box.x + 18, y);
    await page.mouse.down();
    await page.mouse.move(box.x + 95, y, { steps: 5 });
    await page.mouse.up();
    await page.waitForFunction(() => {
        const el = document.querySelector("textarea");
        return el.selectionStart === 0 && el.selectionEnd === 4;
    });
    const apple = await page.evaluate(() => /Mac|iPhone|iPad/.test(navigator.platform));
    await page.keyboard.press(apple ? "Meta+a" : "Control+a");
    await page.keyboard.type("Bob");
    assert.equal(await text.inputValue(), "Bob");
    // Dispatch both the composition and the follow-up DOM notification.
    const compose = (preview, commit) => text.evaluate((el, [preview, commit]) => {
        for (const [type, data] of [["start", ""], ["update", preview], ["end", commit]])
            el.dispatchEvent(new CompositionEvent("composition" + type, { data }));
        if (commit) el.dispatchEvent(new InputEvent("beforeinput", {
            data: commit, inputType: "insertText", cancelable: true,
        }));
    }, [preview, commit]);
    if (engine === "chromium") {
        const session = await page.context().newCDPSession(page);
        await session.send("Input.imeSetComposition", { text: "shi", selectionStart: 3, selectionEnd: 3 });
        await session.send("Input.insertText", { text: "是" });
    } else await compose("shi", "是");
    await compose("ni", "");
    assert.equal(await text.inputValue(), "Bob是");
    await editorTree(page, { focused: "textbox", checked: true, value: "Bob是" });
    // Use the event's DataTransfer, independent of the OS clipboard and site permissions.
    const clip = (kind, value) => text.evaluate((el, [kind, value]) => {
        const transfer = new DataTransfer();
        if (value) transfer.setData("text/plain", value);
        const event = new Event(kind, { bubbles: true, cancelable: true });
        Object.defineProperty(event, "clipboardData", { value: transfer });
        el.dispatchEvent(event);
        if (!event.defaultPrevented) throw Error("unhandled " + kind);
        return transfer.getData("text/plain");
    }, [kind, value]);
    const extra = "😄e\u0301אב";
    await clip("paste", extra);
    assert.equal(await text.inputValue(), "Bob是" + extra);
    const select = (start, end) => text.evaluate((el, [start, end]) => {
        el.setSelectionRange(start, end, "backward");
        el.dispatchEvent(new Event("select"));
    }, [start, end]);
    await select(4, 6);
    if (renderer === "webgl2" && await restore(page)) {
        assert.deepEqual(await text.evaluate(el => [el === document.activeElement,
            el.selectionStart, el.selectionEnd, el.selectionDirection]), [true, 4, 6, "backward"]);
    }
    assert.equal(await clip("copy"), "😄");
    await select(6, 8);
    assert.equal(await clip("copy"), "e\u0301");
    await select(8, 10);
    assert.equal(await clip("cut"), "אב");
    assert.equal(await text.inputValue(), "Bob是😄e\u0301");
    await pointer(page, "Receive updates");
    await page.waitForFunction(() => document.querySelector('[role=checkbox]').getAttribute("aria-checked") === "false");
    assert.equal(await text.count(), 0);
    await editorTree(page, { focused: "checkbox", checked: false });
    await pointer(page, "Save");
    await page.waitForFunction(() => Array.from(document.querySelectorAll("[role=paragraph]"))
        .some(el => el.textContent === "Saved Bob是😄e\u0301"));
    await pointer(page, "Display name");
    await page.waitForFunction(() => document.activeElement.tagName === "TEXTAREA");
    // A menu paste has no synchronous ClipboardEvent. Exercise rejection and
    // close while the asynchronous operation is still pending.
    await page.evaluate(() => {
        window.clipboardErrors = [];
        canvas.addEventListener("scoopclipboarderror", e => clipboardErrors.push(e.detail));
        Object.defineProperty(navigator, "clipboard", { configurable: true, value: {
            readText() { return Promise.reject(Error("denied")); },
        } });
    });
    const menuPaste = async () => {
        await page.mouse.click(box.x + 30, y, { button: "right" });
        await page.getByRole("menuitem", { name: "Paste", exact: true }).click();
    };
    await menuPaste();
    await page.waitForFunction(() => clipboardErrors.length > 0);
    assert.deepEqual(await page.evaluate(() => clipboardErrors), ["read"]);
    await page.evaluate(() => {
        navigator.clipboard.readText = () => new Promise(resolve => { window.latePaste = resolve; });
    });
    await menuPaste();
    await close(page);
    await page.evaluate(() => latePaste("late"));
    await quiet(page);
    assert.deepEqual(await page.evaluate(() => clipboardErrors), ["read"]);
}

async function probeWebGL(page) {
    return page.evaluate(() => {
        const gl = document.createElement("canvas").getContext("webgl2", { stencil: true });
        if (!gl) {
            console.log("no WebGL 2 context available");
            return false;
        }
        console.log(gl.getParameter(gl.VERSION));
        gl.getExtension("WEBGL_lose_context")?.loseContext();
        window.readbacks = 0;
        window.gpuDraws = 0;
        for (const name of ["drawArrays", "drawElements", "drawArraysInstanced", "drawElementsInstanced"]) {
            const draw = WebGL2RenderingContext.prototype[name];
            WebGL2RenderingContext.prototype[name] = function (...args) {
                if (this.canvas === canvas) ++gpuDraws;
                return draw.apply(this, args);
            };
        }
        const read = WebGL2RenderingContext.prototype.readPixels;
        WebGL2RenderingContext.prototype.readPixels = function (...args) {
            if (this.canvas === canvas && args[2] >= canvas.width && args[3] >= canvas.height) ++readbacks;
            return read.apply(this, args);
        };
        return true;
    });
}

// Read the browser's composited output. The application canvas might have a
// discarded GL drawing buffer by the time the next JS task runs.
async function screenshot(page) {
    const png = await page.locator("canvas").first().screenshot({ scale: "css" });
    return page.evaluate(async data => {
        const image = new Image();
        image.src = "data:image/png;base64," + data;
        await image.decode();
        const copy = document.createElement("canvas");
        copy.width = image.width;
        copy.height = image.height;
        const ctx = copy.getContext("2d");
        ctx.drawImage(image, 0, 0);
        const { data: bytes, width } = ctx.getImageData(0, 0, copy.width, copy.height);
        window.pixel = (x, y) => Array.from(bytes.slice((y * width + x) * 4, (y * width + x) * 4 + 3));
        return [copy.width, copy.height];
    }, png.toString("base64"));
}

async function webgl(page) {
    if (!await probeWebGL(page)) return;
    for (const mode of ["first", "discard", "second"]) {
        assert.equal(await page.evaluate(async mode => {
            canvas.width = 320;
            canvas.height = 200;
            canvas.style.width = "160px";
            canvas.style.height = "100px";
            const { default: run } = await import("/sub/webgl.web/app.mjs");
            return run({ canvas, argv: ["demo", mode], write(fd, b) { console.log(fd, new TextDecoder().decode(b)); } });
        }, mode), 0);
        assert.deepEqual(await screenshot(page), [160, 100]);
        const { colors, ink, readbacks, framesSeen } = await page.evaluate(() => {
            let ink = 0;
            for (let y = 48; y < 88; ++y)
                for (let x = 64; x < 134; ++x)
                    if (pixel(x, y).every(c => c < 120)) ++ink;
            return { colors: [pixel(20, 10), pixel(75, 15), pixel(140, 15), pixel(25, 80)], ink, readbacks, framesSeen };
        });
        assert.equal(readbacks + framesSeen, 0);
        if (mode === "second") {
            for (const rgb of colors) assert.deepEqual(rgb, [255, 255, 0]);
            assert.equal(ink, 0);
        } else {
            assert.deepEqual(colors.slice(0, 3), [[255, 0, 0], [0, 0, 255], [0, 255, 0]]);
            assert.ok(colors[3].every((c, i) => Math.abs(c - (i < 2 ? 127 : 255)) <= 2), String(colors));
            assert.ok(ink > 30);
        }
    }
}

async function restore(page, resize = false) {
    if (!await page.evaluate(() => !!canvas.getContext("webgl2").getExtension("WEBGL_lose_context"))) {
        console.log("WEBGL_lose_context unavailable");
        return false;
    }
    await page.evaluate(async resize => {
        const ext = canvas.getContext("webgl2").getExtension("WEBGL_lose_context");
        const lost = new Promise(resolve => canvas.addEventListener("webglcontextlost", resolve, { once: true }));
        ext.loseContext();
        if (!(await lost).defaultPrevented) throw Error("context loss not handled");
        window.restoreDevice = () => ext.restoreContext();
        if (resize) canvas.style.width = "560.125px";
    }, resize);
    await quiet(page);
    const before = await page.evaluate(() => { restoreDevice(); return gpuDraws; });
    await page.waitForFunction(before => gpuDraws > before, before);
    return true;
}

async function expectBlue(page, x, y) {
    await screenshot(page);
    const rgb = await page.evaluate(([x, y]) => pixel(x, y), [x, y]);
    assert.ok(rgb[2] - rgb[0] > 80, String([x, y, ...rgb]));
}

async function gpu(page) {
    if (!await probeWebGL(page)) return;
    await mount(page, "custom", "webgl2");
    await expectBlue(page, 225, 150);
    await page.evaluate(async () => {
        window.other = await start("custom", document.querySelectorAll("canvas")[1], "auto");
        if (other.renderer !== "webgl2") throw Error("auto did not use GL");
        other.close();
        await other.done;
    });
    await page.mouse.click(240, 155);
    await expectBlue(page, 184, 224);
    await restore(page);
    await expectBlue(page, 184, 224);
    await page.evaluate(() => { canvas.style.display = "none"; });
    await page.waitForFunction(() => !canvas.width && !canvas.height);
    await quiet(page);
    await page.evaluate(() => { canvas.style.display = "block"; });
    await page.waitForFunction(() => canvas.width === 500 * devicePixelRatio);
    if (await restore(page, true)) {
        assert.equal(await page.evaluate(() => canvas.width === Math.ceil(560.125 * devicePixelRatio)), true);
        await expectBlue(page, 214, 224);
        await page.mouse.click(287, 166);
        await expectBlue(page, 226, 224);
    }
    await page.waitForFunction(() => {
        if (window.lastDraws !== gpuDraws) {
            window.lastDraws = gpuDraws;
            window.lastChange = performance.now();
        }
        return performance.now() - window.lastChange > 250;
    });
    await quiet(page);
    assert.equal(await page.evaluate(() => framesSeen + readbacks), 0);
    await close(page);
    await page.evaluate(() => { window.gpuDraws = 0; });
    await mount(page, "custom", "webgl2");
    await page.evaluate(async () => {
        const ext = canvas.getContext("webgl2").getExtension("WEBGL_lose_context");
        if (!ext) return;
        const lost = new Promise(resolve => canvas.addEventListener("webglcontextlost", resolve, { once: true }));
        ext.loseContext();
        await lost;
    });
    await close(page);
    assert.equal(await page.evaluate(() => app.renderer), "webgl2");
}

async function gpuState(page) {
    if (await probeWebGL(page)) await state(page, "webgl2");
}

async function gpuEditor(page) {
    if (await probeWebGL(page)) await editor(page, "webgl2");
}

async function selection(page) {
    const gl = await probeWebGL(page);
    const result = await page.evaluate(async gl => {
        const { default: run } = await import("/sub/custom.web/app.mjs");
        let error;
        try { await run({ canvas, renderer: "invalid" }); }
        catch (e) { error = e.name; }
        const test = async (renderer, mode) => {
            const c = document.createElement("canvas");
            document.body.append(c);
            const get = c.getContext.bind(c);
            if (mode === "bound") get("2d");
            const calls = [];
            c.getContext = (type, options) => {
                calls.push(type);
                if (mode === "none" || (mode === "no-gl" && type === "webgl2")) return null;
                if (mode === "invalid-gl") return get(type, { ...options, stencil: false });
                return get(type, options);
            };
            let log = "";
            const write = (fd, bytes) => { if (fd === 2) log += new TextDecoder().decode(bytes); };
            const app = await run({ canvas: c, renderer, write });
            let failure;
            const done = app.done.catch(e => { failure = e.name; });
            if (app.renderer) app.close();
            await done;
            c.remove();
            return [app.renderer, calls, failure || "", log];
        };
        const cases = [];
        for (const [renderer, mode] of [["raster", ""], ["auto", "bound"], ["auto", "no-gl"],
            ["auto", "none"], ["webgl2", "no-gl"], ["raster", "none"]]) cases.push(await test(renderer, mode));
        if (gl) cases.push(await test("auto", "invalid-gl"));
        const first = await run({ canvas });
        const code = await run({ canvas, write() {} });
        first.close();
        return { error, cases, code, first: await first.done };
    }, gl);
    assert.equal(result.error, "TypeError");
    assert.equal(result.first, 0);
    assert.equal(typeof result.code, "number");
    assert.notEqual(result.code, 0);
    const [cpu, bound, disabled, none, strict, noCPU, invalid] = result.cases;
    assert.deepEqual(cpu, ["raster", ["2d"], "", ""]);
    for (const item of [bound, disabled]) assert.deepEqual(item, ["raster", ["webgl2", "2d"], "", ""]);
    for (const [item, calls, diagnostic] of [
        [none, ["webgl2", "2d"], /WebGL 2 and Canvas 2D unavailable/],
        [strict, ["webgl2"], /WebGL 2 unavailable/],
        [noCPU, ["2d"], /Canvas 2D unavailable/],
        ...(gl ? [[invalid, ["webgl2"], /incompatible WebGL 2 canvas attributes/]] : []),
    ]) {
        assert.deepEqual(item.slice(0, 3), [null, calls, "ScoopError"]);
        assert.match(item[3], diagnostic);
    }
}

async function inputs(page) {
    await page.evaluate(async () => {
        window.keyboard = new EventTarget();
        keyboard.boundingRect = new DOMRect();
        Object.defineProperty(navigator, "virtualKeyboard", { configurable: true, value: keyboard });
        const { default: run } = await import("/sub/lifecycle.web/app.mjs");
        window.events = "";
        window.app = await run({ canvas, argv: ["input"], write(fd, b) {
            const text = new TextDecoder().decode(b);
            if (fd === 2) console.error(text);
            else events += text;
        } });
        app.done.catch(error => console.error(error.message));
    });
    const log = () => page.evaluate(() => { const text = events; events = ""; return text.trim().split("\n"); });
    assert.deepEqual(await log(), ["main", "keyboard hidden"]);
    await page.mouse.click(90, 90, { clickCount: 4 });
    assert.deepEqual(await log(), ["down 1","up 1","down 2","up 2","down 3","up 3","down 4","up 4"]);
    await page.mouse.click(130, 90);
    await page.mouse.click(130, 90, {button:"right"});
    assert.deepEqual(await log(), ["down 1","up 1","down 1","up 1"]);
    const wheel = await page.evaluate(() => {
        const result = [];
        for (const [deltaMode, clientX, ctrlKey, cancelable] of [
            [0,90,false,true], [1,90,false,true], [2,90,false,true], [0,390,false,true],
            [0,90,true,true], [0,90,false,false],
        ]) {
            const e = new WheelEvent("wheel", {clientX, clientY:90, ctrlKey, deltaMode, deltaX:-2, deltaY:1, cancelable});
            canvas.dispatchEvent(e);
            result.push(e.defaultPrevented);
        }
        return result;
    });
    assert.deepEqual(wheel, [true,true,true,false,false,false]);
    assert.deepEqual(await log(), ["pixels 2 -1","lines 2 -1","pixels 1000 -300","pixels 2 -1"]);
    await page.evaluate(() => {
        for (const rect of [[8,208,500,250],[48,108,200,40],[0,600,200,50],[0,0,0,0]]) {
            keyboard.boundingRect = new DOMRect(...rect);
            keyboard.dispatchEvent(new Event("geometrychange"));
            keyboard.dispatchEvent(new Event("geometrychange"));
        }
    });
    assert.deepEqual(await log(), ["keyboard 0 200 500 100","keyboard 40 100 200 40","keyboard outside","keyboard hidden"]);
    await page.evaluate(() => {
        const fire = (name,id) => canvas.dispatchEvent(new PointerEvent(name,
            {pointerType:id===7 ? "pen" : "touch", pointerId:id, clientX:60, clientY:70, buttons:0}));
        fire("pointerdown",7);
        fire("pointerdown",8);
        fire("lostpointercapture",7);
        fire("pointercancel",7);
        fire("pointerup",8);
    });
    assert.deepEqual(await log(), ["contact","contact","cancel-contact","end-contact"]);
    await page.mouse.move(80, 235);
    await page.mouse.down();
    await page.mouse.move(150, 235);
    assert.equal(await page.locator("canvas").count(), 3);
    await page.mouse.move(380, 235);
    await page.mouse.up();
    await page.waitForFunction(() => events.includes("done"));
    assert.deepEqual(await log(), ["down 1","cancel","dropped","done"]);
    await page.mouse.move(80,235);
    await page.mouse.down();
    await page.mouse.move(150,235);
    await page.keyboard.press("Escape");
    await page.mouse.up();
    await page.waitForFunction(() => events.includes("cancel-drag"));
    assert.equal(await page.locator("canvas").count(), 2);
    assert.ok(!(await log()).includes("dropped"));
    await page.mouse.move(90,80);
    await page.mouse.down();
    await page.evaluate(() => { window.dispatchEvent(new Event("blur")); window.dispatchEvent(new Event("blur")); });
    await page.mouse.up();
    assert.deepEqual(await log(), ["down 1","cancel"]);
    await close(page);
}

async function editing(page) {
    await mount(page, "editor");
    await pointer(page,"Display name");
    const text = page.locator("textarea");
    await page.waitForFunction(() => document.activeElement.tagName === "TEXTAREA");
    const replacement = await text.evaluate(el => {
        const before = (type,data,cancelable=true) => {
            const event = new InputEvent("beforeinput",{ inputType:type, data, cancelable });
            el.dispatchEvent(event);
            return event.defaultPrevented;
        };
        window.beforeEdit = before;
        const unknown = before("formatBold",null);
        const replaced = before("insertReplacementText","A😄Z",false);
        el.value = "A😄Z";
        el.dispatchEvent(new InputEvent("input",{ inputType:"insertReplacementText", data:"A😄Z" }));
        return [unknown,replaced,el.value];
    });
    assert.deepEqual(replacement,[false,false,"A😄Z"]);
    await text.evaluate(el => {
        beforeEdit("historyUndo");
        if (el.value !== "Alex") throw Error(el.value);
        beforeEdit("historyRedo");
    });
    assert.equal(await text.inputValue(),"A😄Z");
    await text.evaluate(el => {
        el.setSelectionRange(4,4);
        el.dispatchEvent(new Event("select"));
        el.dispatchEvent(new CompositionEvent("compositionstart"));
        el.dispatchEvent(new CompositionEvent("compositionupdate",{data:"shi"}));
        el.dispatchEvent(new CompositionEvent("compositionend",{data:"是"}));
        beforeEdit("insertText","是");
        beforeEdit("insertText","是");
    });
    assert.equal(await text.inputValue(),"A😄Z是是");
    const field = page.locator('[role="textbox"]');
    await field.waitFor({state:"visible"});
    const box = await field.boundingBox();
    await page.mouse.move(box.x+18,box.y+14);
    assert.equal(await page.evaluate(() => canvas.style.cursor),"text");
    const select = () => text.evaluate(el => {
        el.setSelectionRange(0,el.value.length,"backward");
        el.dispatchEvent(new Event("select"));
    });
    await page.evaluate(() => {
        window.clipboardErrors = [];
        canvas.addEventListener("scoopclipboarderror", e => clipboardErrors.push(e.detail));
        Object.defineProperty(navigator, "clipboard", {configurable:true, value:{
            writeText() { return Promise.reject(Error("denied")); },
        }});
    });
    const cut = async () => {
        await select();
        await page.mouse.click(box.x+34,box.y+box.height/2,{button:"right"});
        await page.getByRole("menuitem",{name:"Cut",exact:true}).click({timeout:3000});
    };
    await cut();
    await page.waitForFunction(() => clipboardErrors.length > 0);
    assert.deepEqual(await page.evaluate(() => clipboardErrors),["write"]);
    assert.equal(await text.inputValue(),"A😄Z是是");
    await page.evaluate(() => {
        navigator.clipboard.writeText = value => new Promise(resolve => {
            window.pendingCut = resolve;
            window.written = value;
        });
    });
    await cut();
    assert.equal(await text.inputValue(),"A😄Z是是");
    await text.evaluate(el => {
        el.setSelectionRange(0,0);
        el.dispatchEvent(new Event("select"));
        pendingCut();
    });
    assert.equal(await text.inputValue(),"A😄Z是是");
    await page.keyboard.press("Escape");
    await page.evaluate(() => { navigator.clipboard.writeText = async value => { window.written = value; }; });
    await cut();
    assert.equal(await page.evaluate(() => written),"A😄Z是是");
    assert.equal(await text.inputValue(),"");
    await close(page);
    assert.equal(await page.evaluate(() => canvas.style.cursor),"");
}

let webgpu = engine === "chromium" && process.env.SCOOP_TEST_WEBGPU === "1";
await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
let browser;
try {
    browser = await ({ chromium, firefox, webkit })[engine].launch(
        engine === "chromium" && process.env.CHROME ? { executablePath: process.env.CHROME } : {});
    console.log(engine, browser.version());
    if (engine === "chromium" && process.env.SCOOP_TEST_WEBGPU === "auto") {
        const probe = await browser.newPage();
        await probe.goto("http://127.0.0.1:" + server.address().port + "/");
        webgpu = await probe.evaluate(async () => !!await navigator.gpu?.requestAdapter());
        await probe.close();
        if (!webgpu) console.log("No WebGPU adapter on this runner. Running strict selection tests only for WebGPU.");
    }
    const tests = { noAdapter, ...(webgpu ? { webgpuLifetime } : {}), lifecycle, redraw: page => externalRedraw(page, "raster"),
        gpuRedraw: page => externalRedraw(page, "webgl2"), counter, state, editor, webgl, gpu, gpuEditor, gpuState, selection, inputs, editing,
        ...galleryTests({ engine, webgpu, probeWebGL, mount, close, quiet, screenshot, restore }) };
    for (const name of selected.length ? selected : Object.keys(tests)) {
        if (name === "measureGallery" || name === "measureEditor") {
            assert.equal(engine, "chromium");
            const { measure } = await import("./measure.mjs");
            await measure(browser, "http://127.0.0.1:" + server.address().port + "/", screenshot,
                name === "measureEditor" ? "editor" : "gallery");
            continue;
        }
        for (const ratio of name.startsWith("gallery") ? [1] : name === "inputs" ? [1, 1.5, 2, 3] : ["counter", "gpu"].includes(name) ? [1, 2] : [2]) {
            const page = await browser.newPage({ viewport: { width: 1000, height: 850 }, deviceScaleFactor: ratio });
            if (name.startsWith("gallery")) page.setDefaultTimeout(10000);
            const errors = [];
            page.on("pageerror", error => { console.error(error); errors.push(error.message); });
            page.on("console", m => {
                if (m.type() !== "warning") console.log(m.text());
                if (webgpu && m.type() === "error" && m.text().startsWith("[skia]")) errors.push(m.text());
            });
            await open(page, "http://127.0.0.1:" + server.address().port + "/");
            console.log(name, "DPR", ratio);
            await tests[name](page);
            assert.deepEqual(errors, []);
            await page.close();
        }
    }
} finally {
    await browser?.close();
    server.close();
}
