import { valid } from "#client/wire";
export function textPositions(shape, path, value) {
    return shape.textPositions?.(path, value) ?? spec(shape, path)?.text ?? [];
}
export function spec(shape, path) {
    if (Object.hasOwn(shape.nodes, path))
        return shape.nodes[path];
    const keys = path.split("/");
    for (const [pattern, s] of Object.entries(shape.nodes)) {
        const parts = pattern.split("/");
        if (parts.length === keys.length &&
            parts.every((p, i) => p === "{index}"
                ? /^(0|[1-9]\d*)$/.test(keys[i])
                : /^\{.+\}$/.test(p)
                    ? !!keys[i]
                    : p === keys[i]))
            return s;
    }
    return undefined;
}
export function child(p, k) {
    return p + "/" + k.replaceAll("~", "~0").replaceAll("/", "~1");
}
export function tokens(p) {
    if (p === "")
        return [];
    valid(p.startsWith("/") && !/~(?![01])/.test(p));
    return p
        .slice(1)
        .split("/")
        .map((k) => k.replaceAll("~1", "/").replaceAll("~0", "~"));
}
