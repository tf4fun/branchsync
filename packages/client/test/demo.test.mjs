import { test } from "node:test";
import assert from "node:assert/strict";
import { demo } from "../../../conformance/demo.mjs";
import shape from "../../../examples/reader/shape.json" with { type: "json" };
import {
  Replica,
  read,
  segment,
  write,
  randomId,
  resolve,
  stream,
  Overflow,
} from "../src/index.ts";
test(
  "real TCP: root, same, segment, CAS, outcome, checkpoint and overflow",
  { timeout: 10000 },
  async (t) => {
    const d = await demo();
    t.after(() => d.stop());
    const r = new Replica(shape);
    const it = r.follow(
      d.base,
      { follow: [""], checkMs: 60, quietMs: 20 },
      AbortSignal.timeout(8000),
    );
    try {
      await it.next();
      const root = r.paths.get("").doc;
      const {
        instance,
        results: [head],
      } = await read(d.base, { follow: ["/books/B/op"] });
      const {
        at,
        node: {
          v: { id: expect },
        },
      } = head.snapshot;
      assert.equal(root.books.B.op.id, expect);
      const page = await segment(
        d.base,
        "/books/B/chapters/0/body",
        0,
        instance,
        at,
      );
      assert.ok(root.books.B.chapters[0].body.startsWith(page.segment));
      const id = randomId(),
        q = { id, expect, instance, at };
      assert.equal((await resolve(d.base, "/books/B", q)).outcome, "open");
      const w = { id, expect, kind: "summarize", args: {} };
      assert.deepEqual(await write(d.base, "/books/B", w), { op: id });
      assert.deepEqual(await write(d.base, "/books/B", w), { op: id });
      assert.equal((await resolve(d.base, "/books/B", q)).outcome, "admitted");
      await assert.rejects(
        write(d.base, "/books/B", { ...w, id: randomId() }),
        { status: 409 },
      );
      for await (const e of it) {
        const h = r.paths.get("");
        if (e.check && h.doc.books.B.op.status === "completed") {
          assert.equal(h.appliedVersion, h.verifiedVersion);
          assert.match(h.doc.views.B.latest.text, /摘要/);
          break;
        }
      }
      const same = await read(d.base, { follow: [""], ...r.recovery() });
      assert.deepEqual(same.results[0].snapshot.node, { same: true });
      await r.apply({ rev: same.rev, changes: same.results });
      await assert.rejects(
        stream(d.base, { follow: [""], maxEvent: 512 }).next(),
        Overflow,
      );
    } finally {
      await it.return();
    }
  },
);
test(
  "follow resubscribes after a broken local version chain",
  { timeout: 7000 },
  async (t) => {
    const d = await demo();
    t.after(() => d.stop());
    const op = "/books/B/op";
    const r = new Replica(shape, "stream");
    const it = r.follow(d.base, { follow: [op] }, AbortSignal.timeout(5000));
    try {
      const hello = (await it.next()).value;
      const held = r.paths.get(op);
      held.appliedVersion = 0;
      const id = randomId();
      await write(d.base, "/books/B", {
        id,
        expect: held.doc.id,
        kind: "edit",
        args: { confirm: true, text: "hold" },
      });
      const restored = (await it.next()).value;
      assert.equal(restored.instance, hello.instance);
      assert.equal(restored.changes[0].snapshot.base, null);
      assert.equal(r.paths.get(op).doc.id, id);
    } finally {
      await it.return();
    }
  },
);
