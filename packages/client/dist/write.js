import { b64 } from "#client/digest";
import { request, urlPath } from "#client/read";
export function randomId() {
    return b64(crypto.getRandomValues(new Uint8Array(16)));
}
export function write(base, target, w) {
    return request(`${base}/targets${urlPath(target)}/ops`, w);
}
export function action(base, target, name, args) {
    return request(`${base}/targets${urlPath(target)}/actions/${encodeURIComponent(name)}`, args);
}
export function resolve(base, target, { id, expect, instance, at }) {
    return request(`${base}/targets${urlPath(target)}/ops/${encodeURIComponent(id)}?${new URLSearchParams({ expect, instance, at: String(at) })}`);
}
