import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
const zero = Buffer.alloc(32);
const path = "/views/B/latest";
const window = (text) => ({
  before: zero.toString("base64url"),
  length: Buffer.byteLength(text),
  offset: 0,
  text,
});
// Independent single-segment oracle for fixed Reader header and quoting.
function hash(s) {
  const size = Buffer.alloc(8);
  size.writeBigUInt64BE(BigInt(Buffer.byteLength(s)));
  const part = createHash("sha256").update(zero).update(s).digest();
  const digest = createHash("sha256")
    .update("t")
    .update(size)
    .update(part)
    .digest("base64url");
  return createHash("sha256")
    .update("v" + JSON.stringify({ chapter: 0, text: "#" + digest }))
    .digest()
    .subarray(0, 16)
    .toString("base64url");
}
const frame = (e) => "data:" + JSON.stringify(e) + "\n\n";
const text = "中🙂",
  next = 'new\n\\"/\t\0';
const initial = frame({
  protocol: "branchsync/1",
  schema: "reader.v1",
  instance: "A".repeat(22),
  limits: {
    segmentBytes: 4096,
    maxEvent: 8192,
    checkMs: 1000,
    quietMs: 100,
    heartbeatMs: 15000,
    outcomeDepth: 64,
    profile: "stream",
  },
  rev: 1,
  changes: [
    {
      path,
      snapshot: {
        base: null,
        at: 1,
        hash: hash(text),
        node: { v: { chapter: 0, text: window(text) } },
      },
    },
  ],
});
const delta = frame({
  rev: 2,
  changes: [
    { path, from: 1, ops: [{ op: "set", path: "/text", value: window(next) }] },
  ],
});
const check = frame({ rev: 2, check: [{ path, at: 2, hash: hash(next) }] });
function run(input, ok = true) {
  const r = spawnSync("host/verify", { input, encoding: "utf8" });
  assert.equal(r.status, ok ? 0 : 1, r.stderr);
  return JSON.parse(r.stdout);
}
const encoded = initial.replace(text, "\\u4e2d\\ud83d\\ude42");
assert.equal(run(encoded).finalHash, hash(text));
assert.equal(run(initial + delta).verifiedVersion, 1);
assert.equal(
  run(initial + ":keepalive\n\n" + delta + check).finalHash,
  hash(next),
);
assert.equal(run(initial + delta.slice(0, -1), false).appliedVersion, 1);
assert.equal(
  run(initial + delta + check.replace(hash(next), hash(text)), false)
    .verifiedVersion,
  1,
);
run(initial.replace("🙂", "\\ud83d"), false);
run(initial.replace('"chapter":0', '"chapter":00'), false);
run(initial.replace('"length":7,"offset":0', '"offset":0,"length":7'), false);
run(initial.replace(text, "x".repeat(8192)), false);
const invalid = Buffer.from(initial);
invalid[invalid.indexOf(text)] = 0xff;
run(invalid, false);
const end = frame({
  rev: 3,
  changes: [{ path, end: { reason: "deleted", final: false } }],
});
assert.equal(run(initial + end).appliedVersion, 0);
console.log(
  "SSE one-byte framing, Unicode, set/check/end and malformed input OK",
);
