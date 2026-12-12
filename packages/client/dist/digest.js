import { valid } from "#client/wire";
import { isWellFormed } from "#client/unicode";
export const utf8 = new TextEncoder();
export function jcs(v) {
    if (Array.isArray(v))
        return "[" + v.map(jcs).join(",") + "]";
    if (v !== null && typeof v === "object")
        return ("{" +
            Object.keys(v)
                .sort()
                .map((k) => jcs(k) + ":" + jcs(v[k]))
                .join(",") +
            "}");
    if (typeof v === "number")
        valid(Number.isFinite(v));
    if (typeof v === "string")
        valid(isWellFormed(v));
    return JSON.stringify(v);
}
export function b64(b) {
    return btoa(String.fromCharCode(...b))
        .replaceAll("+", "-")
        .replaceAll("/", "_")
        .replaceAll("=", "");
}
export function un64(s) {
    valid(typeof s === "string" && s.length === 43);
    const b = Uint8Array.from(atob(s.replaceAll("-", "+").replaceAll("_", "/")), (c) => c.charCodeAt(0));
    valid(b64(b) === s);
    return b;
}
export function wireHash(b) {
    return b64(b.subarray(0, 16));
}
export async function sha(...parts) {
    const bytes = parts.map((x) => (typeof x === "string" ? utf8.encode(x) : x));
    const data = new Uint8Array(bytes.reduce((n, b) => n + b.length, 0));
    let i = 0;
    for (const b of bytes) {
        data.set(b, i);
        i += b.length;
    }
    return new Uint8Array(await crypto.subtle.digest("SHA-256", data));
}
