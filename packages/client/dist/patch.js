import { textPositions, tokens } from "#client/shape";
import { utf8 } from "#client/digest";
import { isWellFormed } from "#client/unicode";
import { uint, valid } from "#client/wire";
export function trim(s, n) {
    const bytes = utf8.encode(s);
    valid(isWellFormed(s) && uint(n) <= bytes.length);
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes.subarray(n));
}
function slot(root, p, add = false) {
    const keys = ["root", ...tokens(p)];
    let obj = root;
    for (const [i, k] of keys.entries()) {
        valid(obj !== null && typeof obj === "object");
        if (Array.isArray(obj))
            valid(/^(0|[1-9]\d*)$/.test(k) && Number(k) < obj.length);
        const d = obj;
        if (i === keys.length - 1) {
            valid(add || Object.hasOwn(d, k));
            return { d, k };
        }
        valid(Object.hasOwn(d, k));
        obj = d[k];
    }
    throw Error("missing path");
}
export function get(root, p) {
    const { d, k } = slot({ root }, p);
    return d[k];
}
// Resolve once against the complete value, never against a partially patched node.
export async function mapText(shape, path, value, transform) {
    const positions = textPositions(shape, path, value);
    if (!positions.length)
        return value;
    const ops = [];
    for (const p of positions)
        ops.push({ op: "set", path: p, value: await transform(get(value, p)) });
    return patch(value, ops);
}
export function patch(doc, ops) {
    const root = { root: structuredClone(doc) };
    for (const op of ops) {
        const { d, k } = slot(root, op.path, op.op === "set"), v = d[k];
        switch (op.op) {
            case "set":
                valid(op.value !== undefined);
                Object.defineProperty(d, k, {
                    value: structuredClone(op.value),
                    enumerable: true,
                    writable: true,
                    configurable: true,
                });
                break;
            case "remove":
                valid(op.path !== "");
                if (Array.isArray(d))
                    d.splice(Number(k), 1);
                else
                    delete d[k];
                break;
            case "append":
                if ("text" in op) {
                    valid(typeof v === "string" &&
                        typeof op.text === "string" &&
                        isWellFormed(op.text));
                    d[k] = v + op.text;
                }
                else {
                    valid(Array.isArray(v) && Array.isArray(op.values));
                    d[k] = v.concat(structuredClone(op.values));
                }
                break;
            case "trim":
                if (typeof v === "string")
                    d[k] = trim(v, op.count);
                else {
                    valid(Array.isArray(v) && uint(op.count) <= v.length);
                    v.splice(0, op.count);
                }
                break;
            default:
                throw Error("invalid op");
        }
    }
    return root.root;
}
