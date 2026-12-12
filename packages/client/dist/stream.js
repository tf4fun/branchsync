import { params, valid } from "#client/wire";
export class Overflow extends Error {
    event;
    constructor(event) {
        super(`overflow: ${event.overflow?.bytes} bytes`);
        this.event = event;
    }
}
export async function* sse(body, maxEvent = 1 << 20) {
    const reader = body.getReader();
    const decoder = new TextDecoder("utf-8", { fatal: true });
    let line = [], data = [], size = 0;
    try {
        for (;;) {
            const { done, value } = await reader.read();
            if (done) {
                valid(!size, "truncated SSE");
                return;
            }
            for (const b of value) {
                valid(++size <= maxEvent, "maxEvent exceeded");
                if (b !== 10) {
                    line.push(b);
                    continue;
                }
                if (line.at(-1) === 13)
                    line.pop();
                const s = decoder.decode(Uint8Array.from(line));
                line = [];
                if (s.startsWith("data:"))
                    data.push(s.slice(5).replace(/^ /, ""));
                if (!s) {
                    if (data.length)
                        yield JSON.parse(data.join("\n"));
                    data = [];
                    size = 0;
                }
            }
        }
    }
    finally {
        await reader.cancel().catch(() => { });
    }
}
export async function* stream(base, q, signal) {
    const r = await fetch(`${base}/stream?${params(q)}`, { signal });
    valid(r.ok && r.body, `stream HTTP ${r.status}`);
    let first = true;
    for await (const e of sse(r.body, q.maxEvent)) {
        if (first) {
            valid(e.protocol === "branchsync/1" &&
                e.instance &&
                e.schema &&
                e.limits?.segmentBytes === 4096 &&
                e.limits.profile === (q.profile ?? "strict") &&
                e.limits.maxEvent === (q.maxEvent ?? 1 << 20) &&
                (q.checkMs === undefined || q.checkMs === e.limits.checkMs) &&
                (q.quietMs === undefined || q.quietMs === e.limits.quietMs));
            first = false;
        }
        else
            valid(!e.instance);
        if (e.overflow)
            throw new Overflow(e);
        yield e;
    }
    throw Error("stream disconnected");
}
