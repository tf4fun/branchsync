export type Json = null | boolean | number | string | Json[] | Dict;
export interface Dict {
  [key: string]: Json;
}
export type Op = { path: string } & (
  | { op: "set"; value: Json }
  | { op: "remove" }
  | { op: "trim"; count: number }
  | { op: "append"; text: string }
  | { op: "append"; values: Json[] }
);
export type Node =
  | { same: true }
  | { v: Json }
  | ({ c: Record<string, Node> } & (
      { o: Dict; k: string[] } | { l: number } | { m: string[] }
    ));
export type Check = { path: string; at: number; hash: string };
export type Change = { path: string } & (
  | { snapshot: { base: number | null; at: number; hash: string; node: Node } }
  | { from: number; ops: Op[] }
  | { end: { reason: string; final: boolean } }
);
export type Profile = "strict" | "stream";
export interface Event {
  protocol?: string;
  schema?: string;
  instance?: string;
  rev: number;
  limits?: {
    profile: Profile;
    segmentBytes: number;
    maxEvent: number;
    checkMs: number;
    quietMs: number;
    heartbeatMs: number;
    outcomeDepth: number;
  };
  changes?: Change[];
  check?: Check[];
  overflow?: { bytes: number; paths?: Check[]; all?: true };
}
export interface Query {
  follow: string[];
  window?: Record<string, number>;
  have?: Record<string, number>;
  hash?: Record<string, string>;
  instance?: string;
  profile?: Profile;
  checkMs?: number;
  quietMs?: number;
  maxEvent?: number;
  maxResponse?: number;
}
export function params(q: Query) {
  const p = new URLSearchParams();
  for (const path of q.follow) p.append("follow", path);
  for (const key of ["window", "hash", "have"] as const)
    for (const [path, v] of Object.entries(q[key] ?? {}))
      p.append(key, `${path}:${v}`);
  for (const key of [
    "instance",
    "profile",
    "maxEvent",
    "checkMs",
    "quietMs",
    "maxResponse",
  ] as const)
    if (q[key] != null) p.set(key, String(q[key]));
  return p;
}
export function valid(ok: unknown, reason = "invalid wire data"): asserts ok {
  if (!ok) throw Error(reason);
}
export function uint(n: number) {
  valid(Number.isSafeInteger(n) && n >= 0);
  return n;
}
