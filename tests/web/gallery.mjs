import { observeWebGPU } from "./webgpu.mjs";
// Each marker is a distinct action or fragment in the detail pane, separate
// from the navigation title. Any new, missing or duplicate page fails the tour.
import assert from "node:assert/strict";

const markers = {
    "Settings app": "Save settings",
    "Workspace app": "Project workspace",
    "Data app": "Payments",
    "Conversation app": "Answer questions",
    "Liquid Glass": "Scroll colors",
    "Button": "Continue",
    "NumberBox": "Reset drafts",
    "TimePicker": "Open time picker",
    "ColorPicker": "Color spectrum",
    "CommandBar": "Use narrow toolbar",
    "DocumentTabs": "Disable dragging",
    "ListView": "A selectable collection",
    "GridView": "Sample cards",
    "Input": "Current value: Scoop",
    "Checkbox": "Accept terms",
    "Badge": "Ghost",
    "Spinner": "A loading indicator",
    "GIF / Sprite": "Orbital relay",
    "Card": "Toggle size",
    "Separator": "Scoop workspace",
    "Aspect Ratio": "Cover",
    "Alert": "Unable to save changes",
    "Empty": "Toggle media",
    "Avatar": "Avatar groups",
    "Skeleton": "Reveal content",
    "Progress": "Advance 20%",
    "Typography": "scoop build",
    "Kbd": "Navigate",
    "Label": "Send me product updates",
    "Button Group": "Report",
    "Item": "Change width",
    "Switch": "Airplane mode",
    "Toggle": "Show preview",
    "Input OTP": "Focus code",
    "Radio Group": "Comfortable",
    "Toggle Group": "Bold",
    "Slider": "Volume: 35%",
    "Textarea": "Wrap: on",
    "Input Group": "Move addons",
    "Field": "Layout",
    "Direction": "Inherited layout",
    "Scroll Area": "Bars: Auto",
    "Collapsible": "Disable panels",
    "Accordion": "Reorder items",
    "Tabs": "Reorder tabs",
    "Breadcrumb": "Narrow path",
    "Pagination": "Disable paging",
    "Popover": "Cycle side",
    "Tooltip": "Show",
    "Hover Card": "@scoop",
    "Dialog": "Edit profile",
    "Alert Dialog": "Delete project",
    "Sheet": "Open settings",
    "Dropdown Menu": "Open menu",
    "Context Menu": "Right-click here",
    "Menubar": "Edit",
    "Select": "Fruit",
    "Command": "设置编辑器",
    "Combobox": "Show options",
    "Navigation Menu": "Guides",
    "Resizable": "Disable handles",
    "Carousel": "Slide 1",
    "Drawer": "Snap points",
    "Sidebar": "Icon",
    "Toast": "Loading",
    "Calendar": "Range",
    "Date Picker": "Birthday",
    "Table": "Paid",
    "Data Table": "USD 425",
    "Tree": "Find tree nodes",
    "Chart": "Pie / Donut",
    "Message Scroller": "Assistant",
    "Bubble": "Next variant",
    "Message": "Stream update",
    "Marker": "New messages",
    "Attachment": "Next size",
    "Trace": "External toggle",
    "Questionnaire": "简体中文",
};

function install() {
    window.nodes = (role, name) => Array.from(document.querySelectorAll("[role]")).filter(el =>
        (!role || el.getAttribute("role") === role) &&
        (name === undefined || (el.getAttribute("aria-label") || el.innerText) === name) &&
        el.getBoundingClientRect().width > 0);
    window.catalog = () => nodes("button").map(el => el.getAttribute("aria-label"))
        .filter(name => name !== "Appearance" && name !== "Clear search");
}

async function action(page, name, role = "button") {
    await page.waitForFunction(([role, name]) => nodes(role, name).length, [role, name]);
    await page.evaluate(([role, name]) => nodes(role, name)[0].click(), [role, name]);
}

async function pointerAt(page, role, name) {
    const [x, y] = await page.evaluate(([role, name]) => {
        const r = nodes(role, name)[0].getBoundingClientRect();
        return [r.left + r.width / 2, r.top + r.height / 2];
    }, [role, name]);
    await page.mouse.click(x, y);
    await settle(page);
}

async function settle(page) {
    await page.evaluate(async () => {
        for (let i = 0; i < 3; ++i) await new Promise(requestAnimationFrame);
    });
}

async function detail(page, name) {
    await action(page, name);
    await page.waitForFunction(([name, marker]) => {
        const bounds = canvas.getBoundingClientRect();
        return nodes("button", "Examples").length && nodes("paragraph", name).length &&
            nodes().some(el => {
                const { top, left } = el.getBoundingClientRect();
                const text = el.getAttribute("aria-label") || el.innerText;
                return el.getAttribute("role") !== "region" && top > bounds.top + 46 &&
                    top < bounds.bottom && left >= bounds.left && left < bounds.right && text.includes(marker);
            });
    }, [name, markers[name]], { timeout: 8000 });
}

async function back(page) {
    await action(page, "Examples");
    await page.waitForFunction(() => nodes("textbox", "Search examples").length);
}

async function size(page, width, height = 760) {
    await page.evaluate(([w, h]) => {
        canvas.style.width = w + "px";
        canvas.style.height = h + "px";
    }, [width, height]);
    await settle(page);
}

export function galleryTests({ engine, webgpu, probeWebGL, mount, close, quiet, screenshot, restore }) {
    async function start(page, renderer) {
        if (renderer === "webgl2" && !await probeWebGL(page)) return false;
        if (renderer === "webgpu") await observeWebGPU(page);
        await size(page, 500);
        await page.evaluate(install);
        await mount(page, "gallery", renderer);
        await page.waitForFunction(() => nodes("textbox", "Search examples").length);
        return true;
    }

    async function tour(page, renderer) {
        if (!await start(page, renderer)) return;
        const titles = await page.evaluate(() => catalog());
        assert.deepEqual(titles, Object.keys(markers));
        for (const name of titles) {
            try {
                await detail(page, name);
                await screenshot(page);
                const ink = await page.evaluate(() => {
                    const base = pixel(3, 100);
                    let count = 0;
                    for (let y = 64; y < 730; y += 3)
                        for (let x = 28; x < 470; x += 3)
                            if (pixel(x, y).some((v, i) => Math.abs(v - base[i]) > 45)) ++count;
                    return count;
                });
                assert.ok(ink > 20, "empty detail area");
                await back(page);
            } catch (error) {
                throw Error(renderer + " / " + name, { cause: error });
            }
        }
        console.log(renderer, titles.length, "gallery pages");
        await settle(page);
        await quiet(page);
        if (renderer !== "raster") assert.equal(await page.evaluate(() => framesSeen + readbacks), 0);
        await close(page);
    }

    async function tasks(page, renderer) {
        if (!await start(page, renderer)) return;
        const press = (name, role) => action(page, name, role);
        const has = text => page.waitForFunction(s => nodes().some(el =>
            (el.getAttribute("aria-label") || el.innerText).includes(s)), text, { timeout: 8000 });
        await detail(page, "Tree");
        await press("Load Remote");
        await has("first Remote request fails");
        await press("Retry loading Remote");
        await has("remote-1.scoop");
        await back(page);
        await detail(page, "Toast");
        await press("Save workspace");
        await has("Task completed");
        await press("Save workspace");
        await has("Saving…");
        await press("Close latest");
        await back(page);
        await detail(page, "Message Scroller");
        await press("Stream reply");
        await press("Load image");
        await has("Project illustration ready");
        await has("Reply complete");
        await press("Stream reply");
        await press("Stop");
        await back(page);
        await detail(page, "Questionnaire");
        await press("Design", "radio");
        await press("Next");
        await press("Search documents", "checkbox");
        await press("Next");
        await press("Skip");
        await press("Submit");
        await has("Submitted 3 answers");
        await back(page);
        await detail(page, "Conversation app");
        await pointerAt(page, "textbox", "Write a message");
        await page.keyboard.insertText("你好 Scoop");
        await press("Send");
        await has("你好 Scoop");
        await has("Reply complete");
        await back(page);
        await detail(page, "Message Scroller");
        await press("Stream reply");
        await press("Load image");
        await close(page);
    }

    async function interactions(page, renderer) {
        if (!await start(page, renderer)) return;
        const press = (name, role) => action(page, name, role);
        const visible = (role, name) => page.waitForFunction(([role, name]) =>
            nodes(role, name).length, [role, name], { timeout: 6000 });
        const field = async (name, text) => {
            await pointerAt(page, "textbox", name);
            await page.waitForFunction(() => document.activeElement.tagName === "TEXTAREA");
            await page.keyboard.insertText(text);
            await page.waitForFunction(t => document.querySelector("textarea")?.value.includes(t), text);
        };
        await size(page, 375);
        await field("Search examples", "zzzzzz");
        await page.waitForFunction(() => catalog().length === 0);
        await visible("paragraph", "No matching examples");
        await press("Clear search");
        await page.waitForFunction(n => catalog().length === n, Object.keys(markers).length);
        await size(page, 500);
        await detail(page, "Input");
        await field("", "中文");
        await size(page, 719);
        await visible("button", "Examples");
        await size(page, 720);
        await visible("textbox", "Search examples");
        await size(page, 1000);
        await page.waitForFunction(() => nodes("textbox", "").some(e => e.getAttribute("aria-valuetext")?.includes("中文")));
        await size(page, 500);
        await press("Appearance");
        await visible("button", "Style");
        for (const style of ["macOS", "Material", "Fluent", "Liquid Glass", "shadcn"]) {
            console.log(renderer, style);
            await press("Style");
            await press(style, "menuitem");
            await page.waitForFunction(style => nodes("button", "Style")[0]?.getAttribute("aria-valuetext") === style, style);
            assert.ok(await page.evaluate(() => nodes("textbox", "").some(e => e.getAttribute("aria-valuetext")?.includes("中文"))));
            await back(page);
            await detail(page, "ListView");
            await press("Focus item 4001");
            await visible("paragraph", "Item 4001");
            await back(page);
            await detail(page, "Dialog");
            await press("Edit profile");
            await visible("dialog", "Edit profile");
            await press("Cancel");
            await page.waitForFunction(() => !nodes("dialog").length);
            await back(page);
            await detail(page, "Liquid Glass");
            await press("Scroll colors");
            await settle(page);
            await back(page);
            await detail(page, "Workspace app");
            await press("Preview", "tab");
            await page.waitForFunction(() => nodes("tab", "Preview")[0]?.getAttribute("aria-selected") === "true");
            await press("Document", "tab");
            await back(page);
            await detail(page, "Input");
            await press("Appearance");
        }
        if (renderer === "webgl2") {
            await restore(page);
            await visible("button", "Style");
            assert.ok(await page.evaluate(() => nodes("textbox", "").some(e => e.getAttribute("aria-valuetext")?.includes("中文"))));
        }
        await page.emulateMedia({ reducedMotion: "reduce" });
        await visible("button", "Motion: System (Off)");
        await page.emulateMedia({ reducedMotion: "no-preference" });
        await visible("button", "Motion: System (On)");
        await press("Dark theme");
        await visible("button", "Light theme");
        await press("Switch to RTL");
        await visible("button", "Switch to LTR");
        await press("Switch to LTR");
        await press("Light theme");
        await back(page);
        await detail(page, "Textarea");
        await field("Message", "你好");
        await back(page);
        await detail(page, "Input OTP");
        await field("Verification code", "123");
        await back(page);
        await detail(page, "Resizable");
        const handle = () => page.evaluate(() => {
            const r = nodes("separator", "Resize panels")[0].getBoundingClientRect();
            return [r.left + r.width / 2, r.top + r.height / 2];
        });
        const [x, y] = await handle();
        await page.mouse.move(x, y);
        await page.waitForFunction(() => canvas.style.cursor === "ew-resize");
        await page.mouse.down();
        await page.mouse.move(x + 24, y, { steps: 4 });
        await page.mouse.up();
        await settle(page);
        assert.ok((await handle())[0] > x + 10);
        await back(page);
        await detail(page, "Date Picker");
        await press("Open calendar");
        await visible("button", "Next month");
        await press("Next month");
        await page.waitForFunction(() => nodes("dialog").length > 0);
        await page.mouse.click(10, 160);
        await page.waitForFunction(() => !nodes("dialog").length);
        await back(page);
        await detail(page, "Data Table");
        await press("Amount");
        await visible("columnheader", "Amount ↑1");
        await back(page);
        await detail(page, "Settings app");
        await press("Save settings");
        await visible("group", "Email is required.");
        await back(page);
        await detail(page, "Chart");
        await press("Radar");
        await press("Update values");
        await settle(page);
        await close(page);
    }

    async function galleryHost(page) {
        await page.goto(new URL("/sub/gallery.html", page.url()).href);
        await page.waitForFunction(() => document.querySelector("output").textContent.startsWith("Renderer"));
        const canvas = await page.locator("canvas").elementHandle();
        await page.locator("#cpu").click();
        await page.waitForFunction(() => document.querySelector("output").textContent.endsWith("raster"));
        assert.equal(await canvas.evaluate(el => el.isConnected), false);
        await page.locator("#stop").click();
        await page.waitForFunction(() => document.querySelector("output").textContent === "Closed · 0");
        assert.equal(await page.locator("textarea,[role],canvas[tabindex]").count(), 0);
        await page.route("**/gallery.web/*.ttf", route => route.fulfill({ status: 404 }));
        await page.locator("#auto").click();
        await page.waitForFunction(() => document.querySelector("output").textContent.includes("404"));
        assert.equal(await page.locator("textarea,[role],canvas[tabindex]").count(), 0);
    }

    return {
        ...(webgpu ? {
            galleryWebGPU: page => interactions(page, "webgpu"),
            galleryWebGPUTasks: page => tasks(page, "webgpu"),
            galleryWebGPUTour: page => tour(page, "webgpu"),
        } : {}),
        galleryHost,
        gallery: page => interactions(page, "raster"),
        galleryGpu: page => interactions(page, "webgl2"),
        galleryTasks: page => tasks(page, "raster"),
        galleryGpuTasks: page => tasks(page, "webgl2"),
        ...(engine === "chromium" ? {
            galleryTour: page => tour(page, "raster"),
            galleryGpuTour: page => tour(page, "webgl2"),
        } : {}),
    };
}
