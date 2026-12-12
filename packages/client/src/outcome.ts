export type Evidence = {
  id: string;
  expect: string;
  instance: string;
  at: number;
};
export type Outcome<T = string> =
  | { outcome: "open" | "superseded" }
  | { outcome: "admitted"; record: T }
  | { outcome: "unknown"; reason: "released" | "restarted" | "expired" };
export function outcome(
  t: {
    instance: string;
    op: string;
    heldSince: number | null;
    ops: { id: string; after: string | null }[];
  },
  q: Evidence,
): Outcome {
  if (t.instance !== q.instance)
    return { outcome: "unknown", reason: "restarted" };
  if ((t.heldSince ?? 0) > q.at)
    return { outcome: "unknown", reason: "released" };
  if (t.ops.some((r) => r.id === q.id))
    return { outcome: "admitted", record: q.id };
  if (t.op === q.expect) return { outcome: "open" };
  if (t.ops.some((r) => r.after === q.expect)) return { outcome: "superseded" };
  return { outcome: "unknown", reason: "expired" };
}
