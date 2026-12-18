const { memory, scoop_main } = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports;
const m = new DataView(memory.buffer);
const tiny = WIDTH === 32 ? 2 ** -149 : Number.MIN_VALUE;
for (const [x, y] of [
    [5.125, -2], [-2, 1], [-0, 0], [0, -0], [1, Infinity], [-Infinity, Infinity],
    [Infinity, 1], [NaN, NaN], [1, NaN], [NaN, 1], [1e20, 3], [tiny * 5, tiny * 2],
    [1e30, tiny * 3], [-258.2, 31], [149.9, 7], [256, 128], [0, 0.25]
]) {
    m.setFloatWIDTH(4096, x, true);
    m.setFloatWIDTH(4104, y, true);
    const a = m.getFloatWIDTH(4096, true);
    const b = m.getFloatWIDTH(4104, true);
    const cmp = a === b || (isNaN(a) && isNaN(b)) ? 0 : isNaN(a) || a > b ? 1 : -1;
    const actual = scoop_main();
    const rem = m.getFloatWIDTH(4112, true);
    const sat = (lo, hi) => Math.min(hi, Math.max(lo, Math.trunc(a) || 0));
    if (!Object.is(rem, a % b) || actual !== cmp || m.getUint8(4122) !== Number(cmp === 0)
        || m.getInt8(4120) !== sat(-128, 127) || m.getUint8(4121) !== sat(0, 255)) {
        throw Error("FloatWIDTH " + [a, b, actual, cmp, rem, a % b]);
    }
}
