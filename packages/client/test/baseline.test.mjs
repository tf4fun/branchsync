import { test } from "node:test";
import assert from "node:assert/strict";
import data from "../../../conformance/vectors/r4-baseline/protocol-r4-hash-vectors.json" with { type: "json" };
import outcomes from "../../../conformance/vectors/r4-baseline/protocol-r4-outcome-vectors.json" with { type: "json" };
import {
  segments,
  child,
  textHash,
  treeHash,
  outcome,
  patch,
  b64,
  sha,
  utf8,
  trim,
  L,
  Replica,
  wireHash,
  sse,
} from "../src/index.ts";
const hex = (b) => Buffer.from(b).toString("hex");
// Only the fixture adapter interprets the legacy position rules.
function fixture(nodes, p, x) {
  const { kind = "value", value, rule } = x;
  const text = [];
  nodes[p] = { kind, text, rule };
  if (kind === "list")
    return x.items.map((v, i) => fixture(nodes, child(p, String(i)), v));
  if (kind !== "value")
    return {
      ...x.fields,
      ...Object.fromEntries(
        Object.entries(x.children).map(([k, v]) => [
          k,
          fixture(nodes, child(p, k), v),
        ]),
      ),
    };
  if (rule === "terminal") text.push("/output");
  if (rule === "outputView") text.push("/text");
  return value;
}
function positions(path, value) {
  const { rule, text: fixed } = this.nodes[path];
  const text = [];
  if (rule === "entry") {
    for (const [k, a] of [
      ["chunks", value.chunks],
      ["summary", value.summary],
      ["call/content", value.call?.content],
    ])
      a?.forEach((v, i) => {
        if (v.content?.type === "text") text.push(`/${k}/${i}/content/text`);
      });
  } else return fixed;
  return text;
}
for (const x of data.text)
  test("text " + x.name, async () => {
    assert.equal(L, data.L);
    const bytes = utf8.encode(x.text);
    assert.equal(bytes.length, x.length);
    let state = new Uint8Array(32);
    const chain = [],
      sizes = [];
    for (const b of segments(bytes)) {
      sizes.push(b.length);
      state = await sha(state, b);
      chain.push(hex(state));
    }
    assert.deepEqual(sizes, x.segments);
    assert.deepEqual(chain, x.chain);
    assert.equal(hex(await textHash(x.text)), x.hash);
  });
for (const x of data.windows)
  test("window " + x.name, async () => {
    assert.equal(
      hex(await textHash({ ...x, before: b64(Buffer.from(x.before, "hex")) })),
      x.hash,
    );
  });
for (const x of [...data.nodes, ...data.values])
  test("Merkle " + x.name, async () => {
    const nodes = {},
      doc = fixture(nodes, "", x.node ?? x);
    const shape = { nodes, textPositions: positions };
    assert.equal(hex(await treeHash(shape, "", doc)), x.hash);
  });
test("dynamic entry positions follow full, windowed and patched chunks", async () => {
  const path = "/entries/2";
  const shape = {
    nodes: { [path]: { kind: "value", rule: "entry", text: ["/wrong"] } },
    textPositions: positions,
  };
  const prefix = "a".repeat(L);
  const entry = (text) => ({
    chunks: [
      { content: { type: "image", text: "literal" } },
      { content: { type: "text", text } },
    ],
  });
  const v = entry({
    offset: L,
    length: L + 3,
    text: "中",
    before: b64(await sha(new Uint8Array(32), utf8.encode(prefix))),
  });
  const hash = wireHash(await treeHash(shape, path, entry(prefix + "中")));
  const replica = new Replica(shape);
  await replica.apply({
    rev: 1,
    changes: [{ path, snapshot: { at: 1, base: null, node: { v }, hash } }],
  });
  const ops = [
    { op: "trim", path: "/chunks", count: 1 },
    { op: "append", path: "/chunks/0/content/text/text", text: "!" },
    { op: "set", path: "/chunks/0/content/text/length", value: L + 4 },
  ];
  await replica.apply({ rev: 2, changes: [{ path, from: 1, ops }] });
  const full = entry(prefix + "中!");
  full.chunks.shift();
  const expected = wireHash(await treeHash(shape, path, full));
  assert.equal(replica.paths.get(path).hash, expected);
  await replica.apply({ rev: 2, check: [{ path, at: 2, hash: expected }] });
  assert.equal(replica.paths.get(path).verifiedVersion, 2);
});
for (const x of outcomes.cases)
  test("outcome " + x.name, () =>
    assert.deepEqual(outcome(x.target, x.request), x.expected),
  );
test("D01 byte trim and atomic patch", () => {
  const s = "中🙂abc";
  assert.equal(trim(s, 3), "🙂abc");
  assert.equal(trim(s, 7), "abc");
  assert.equal(trim("a\ufeff", 1), "\ufeff");
  const doc = { s };
  for (const count of [1, 2, 4, 5, 6, -1, 1.5, 12])
    assert.throws(() =>
      patch(doc, [
        { op: "append", path: "/s", text: "!" },
        { op: "trim", path: "/s", count },
      ]),
    );
  assert.deepEqual(doc, { s });
});
test("delta snapshot reuses omitted children; same rehashes local data", async () => {
  const shape = { nodes: { "": { kind: "map" }, "/{key}": { kind: "value" } } };
  const r = new Replica(shape);
  async function install(at, base, doc, node) {
    const hash = wireHash(await treeHash(shape, "", doc));
    await r.apply({
      rev: at,
      changes: [{ path: "", snapshot: { at, base, hash, node } }],
    });
  }
  await install(
    1,
    null,
    { a: 1, b: 2 },
    { m: ["a", "b"], c: { a: { v: 1 }, b: { v: 2 } } },
  );
  await install(3, 1, { a: 1, b: 4 }, { m: ["a", "b"], c: { b: { v: 4 } } });
  assert.deepEqual(r.paths.get("").doc, { a: 1, b: 4 });
  r.paths.get("").doc.a = 0;
  await assert.rejects(
    install(3, 3, { a: 1, b: 4 }, { same: true }),
    /hash mismatch/,
  );
  assert.equal(r.paths.size, 0);
});
test("single byte SSE, CRLF, comments, budget and truncation", async () => {
  const frame = 'data:{"x":"中🙂"}\r\n\r\n';
  const parse = (text, max) =>
    Array.fromAsync(
      sse(
        ReadableStream.from(
          [...utf8.encode(text)].map((b) => Uint8Array.of(b)),
        ),
        max,
      ),
    );
  assert.deepEqual(await parse(":ok\n\n" + frame), [{ x: "中🙂" }]);
  await assert.rejects(parse(frame, utf8.encode(frame).length - 1), /maxEvent/);
  await assert.rejects(parse(frame.slice(0, -1)), /truncated/);
});
test("strict multi-path rollback, stream invalidation and restart", async () => {
  const shape = { id: "test", nodes: { "/{key}": { kind: "value" } } };
  const change = async (path, v) => ({
    path,
    snapshot: {
      at: v,
      base: null,
      node: { v },
      hash: wireHash(await treeHash(shape, path, v)),
    },
  });
  for (const profile of ["strict", "stream"]) {
    const r = new Replica(shape, profile);
    await r.apply({
      instance: "first",
      rev: 1,
      changes: [await change("/a", 1), await change("/b", 1)],
    });
    const bad = await change("/b", 2);
    bad.snapshot.node.v = 3;
    await assert.rejects(
      r.apply({ rev: 2, changes: [await change("/a", 2), bad] }),
      /hash mismatch/,
    );
    assert.equal(r.paths.get("/a").doc, 1);
    assert.equal(r.paths.has("/b"), profile === "strict");
    assert.deepEqual(r.recovery().have, { "/a": 1 });
    await r.apply({
      instance: "second",
      rev: 1,
      changes: [await change("/b", 1)],
    });
    assert.deepEqual([...r.paths.keys()], ["/b"]);
  }
});
