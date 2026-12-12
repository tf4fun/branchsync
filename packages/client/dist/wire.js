export function params(q) {
    const p = new URLSearchParams();
    for (const path of q.follow)
        p.append("follow", path);
    for (const key of ["window", "hash", "have"])
        for (const [path, v] of Object.entries(q[key] ?? {}))
            p.append(key, `${path}:${v}`);
    for (const key of [
        "instance",
        "profile",
        "maxEvent",
        "checkMs",
        "quietMs",
        "maxResponse",
    ])
        if (q[key] != null)
            p.set(key, String(q[key]));
    return p;
}
export function valid(ok, reason = "invalid wire data") {
    if (!ok)
        throw Error(reason);
}
export function uint(n) {
    valid(Number.isSafeInteger(n) && n >= 0);
    return n;
}
