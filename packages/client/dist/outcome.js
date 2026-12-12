export function outcome(t, q) {
    if (t.instance !== q.instance)
        return { outcome: "unknown", reason: "restarted" };
    if ((t.heldSince ?? 0) > q.at)
        return { outcome: "unknown", reason: "released" };
    if (t.ops.some((r) => r.id === q.id))
        return { outcome: "admitted", record: q.id };
    if (t.op === q.expect)
        return { outcome: "open" };
    if (t.ops.some((r) => r.after === q.expect))
        return { outcome: "superseded" };
    return { outcome: "unknown", reason: "expired" };
}
