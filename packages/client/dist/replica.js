import { uint, valid, } from "#client/wire";
import { child, spec } from "#client/shape";
import { patch } from "#client/patch";
import { wireHash } from "#client/digest";
import { treeHash } from "#client/tree-hash";
import { stream, Overflow } from "#client/stream";
function expand(shape, path, n, old) {
    if ("same" in n) {
        valid(n.same === true && old !== undefined);
        return old;
    }
    const kind = spec(shape, path)?.kind;
    if ("v" in n) {
        valid(kind === "value");
        return structuredClone(n.v);
    }
    valid(kind === ("l" in n ? "list" : "m" in n ? "map" : "object"));
    const prior = old !== null && typeof old === "object"
        ? old
        : {};
    function load(k) {
        const prev = Object.hasOwn(prior, k) ? prior[k] : undefined;
        if (Object.hasOwn(nc, k))
            return expand(shape, child(path, k), nc[k], prev);
        valid(prev !== undefined, "missing snapshot child");
        return prev;
    }
    const nc = n.c;
    if ("l" in n) {
        valid(uint(n.l) <= Object.keys(nc).length + Object.keys(prior).length);
        valid(Object.keys(nc).every((k) => String(+k) === k && uint(+k) < n.l));
        return Array.from({ length: n.l }, (_, i) => load(String(i)));
    }
    const keys = "k" in n ? n.k : n.m, set = new Set(keys);
    valid(set.size === keys.length && Object.keys(nc).every((k) => set.has(k)));
    return {
        ...("o" in n ? n.o : {}),
        ...Object.fromEntries(keys.map((k) => [k, load(k)])),
    };
}
export class Replica {
    shape;
    profile;
    instance;
    generation = 0;
    windows = new Map();
    refresh = new Set();
    paths = new Map();
    constructor(shape, profile = "strict") {
        this.shape = shape;
        this.profile = profile;
    }
    recovery() {
        const have = Object.fromEntries([...this.paths]
            .filter(([p, h]) => !this.refresh.has(p) && h.appliedVersion === h.verifiedVersion)
            .map(([p, h]) => [p, h.appliedVersion]));
        return { instance: this.instance, have };
    }
    async apply(e, generation = this.generation) {
        if (e.overflow)
            throw new Overflow(e);
        uint(e.rev);
        valid(e.schema === undefined || e.schema === this.shape.id);
        valid(generation === this.generation, "obsolete subscription");
        valid(Number(!!e.changes) + Number(!!e.check) === 1);
        const next = e.instance && this.instance !== e.instance
            ? new Map()
            : new Map(this.paths);
        const seen = new Set();
        for (const c of e.changes ?? e.check) {
            const p = c.path, h = next.get(p), at = h?.appliedVersion ?? -1;
            valid(!seen.has(p));
            seen.add(p);
            try {
                if ("end" in c) {
                    next.delete(p);
                    continue;
                }
                if ("ops" in c) {
                    if (e.rev <= at)
                        continue;
                    if (!h || c.from !== at)
                        throw new Gap(p);
                    const doc = patch(h.doc, c.ops);
                    const hash = wireHash(await treeHash(this.shape, p, doc));
                    next.set(p, {
                        doc,
                        hash,
                        appliedVersion: e.rev,
                        verifiedVersion: h.verifiedVersion,
                    });
                    continue;
                }
                const s = "snapshot" in c ? c.snapshot : c;
                valid(uint(s.at) <= e.rev);
                if (s.at < at)
                    continue;
                let doc;
                if (s.at === at) {
                    valid(h);
                    if ("node" in s && "same" in s.node)
                        valid(s.node.same === true && s.base === at);
                    doc = h.doc;
                }
                else {
                    if (!("node" in s))
                        throw new Gap(p);
                    valid(s.base === null || (h && s.base === at));
                    valid(!("same" in s.node));
                    doc = expand(this.shape, p, s.node, s.base === null ? undefined : h?.doc);
                }
                valid(wireHash(await treeHash(this.shape, p, doc)) === s.hash, "hash mismatch " + p);
                next.set(p, {
                    doc,
                    hash: s.hash,
                    appliedVersion: s.at,
                    verifiedVersion: s.at,
                });
            }
            catch (err) {
                if (generation === this.generation &&
                    (!(err instanceof Gap) || h?.verifiedVersion !== at)) {
                    // A rejected candidate must not partially replace a strict commit.
                    // A failed check of installed content invalidates the content itself.
                    const candidate = "ops" in c || ("snapshot" in c && c.snapshot.at > at);
                    if (this.profile === "strict" &&
                        candidate &&
                        h?.verifiedVersion === at)
                        this.refresh.add(p);
                    else
                        this.paths.delete(p);
                }
                throw err;
            }
        }
        valid(generation === this.generation, "obsolete subscription");
        if (e.instance && this.instance !== e.instance)
            this.refresh.clear();
        for (const p of seen)
            this.refresh.delete(p);
        this.instance = e.instance ?? this.instance;
        this.paths = next;
    }
    // A single iterator owns the subscription, so an obsolete connection cannot install late events.
    async *follow(base, q, signal) {
        const generation = ++this.generation;
        for (const p of q.follow) {
            if (this.windows.get(p) !== q.window?.[p])
                this.paths.delete(p);
            this.windows.set(p, q.window?.[p]);
        }
        let failures = 0;
        while (!signal?.aborted && generation === this.generation) {
            const { instance, have } = this.recovery();
            try {
                for await (const e of stream(base, {
                    ...q,
                    instance,
                    have: Object.fromEntries(Object.entries(have).filter(([p]) => q.follow.includes(p))),
                    profile: this.profile,
                }, signal)) {
                    await this.apply(e, generation);
                    failures = 0;
                    yield e;
                }
            }
            catch (err) {
                if (signal?.aborted || generation !== this.generation)
                    return;
                if (err instanceof Overflow || ++failures > 3)
                    throw err;
                await new Promise((r) => setTimeout(r, 50 * failures));
            }
        }
    }
}
export class Gap extends Error {
}
