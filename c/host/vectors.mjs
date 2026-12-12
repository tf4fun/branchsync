import hashes from "../../conformance/vectors/r4-baseline/protocol-r4-hash-vectors.json" with { type: "json" };
import outcomes from "../../conformance/vectors/r4-baseline/protocol-r4-outcome-vectors.json" with { type: "json" };
// Transport fixtures only; C computes each digest and decision.
for (const x of [...hashes.text, ...hashes.windows]) {
  console.log("T", x.offset ?? 0, x.length, x.before ?? "0".repeat(64), x.hash);
  process.stdout.write(x.text + "\n");
}
for (const { target: t, request: q, expected: e } of outcomes.cases) {
  console.log(
    "O",
    t.instance,
    q.instance,
    t.heldSince ?? 0,
    q.at,
    t.op,
    q.id,
    q.expect,
    e.outcome,
    t.ops.length,
  );
  for (const r of t.ops) console.log(r.id, r.after ?? "-");
}
