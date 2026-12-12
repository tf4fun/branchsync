import { params, valid } from "#client/wire";
export async function request(url, body) {
    const r = await fetch(url, body === undefined
        ? {}
        : {
            method: "POST",
            headers: { "Content-Type": "application/json" },
            body: JSON.stringify(body),
        });
    if (!r.ok)
        throw Object.assign(Error(`HTTP ${r.status}: ${await r.text()}`), {
            status: r.status,
        });
    return r.json();
}
export function urlPath(path) {
    return path
        .split("/")
        .map((k) => {
        valid(k !== "." && k !== "..");
        return encodeURIComponent(k);
    })
        .join("/");
}
export function read(base, q) {
    return request(`${base}/read?${params(q)}`);
}
export function segment(base, path, index, instance, at) {
    return request(`${base}/nodes${urlPath(path)}/segments/${index}?${new URLSearchParams({ instance, at: String(at) })}`);
}
