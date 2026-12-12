import { type Shape, child, spec } from "#client/shape";
import { type Dict, type Json, uint, valid } from "#client/wire";
import { sha, b64, un64, jcs, utf8 } from "#client/digest";
import { mapText } from "#client/patch";
import { isWellFormed } from "#client/unicode";
export const L = 4096;
function u64(n: number) {
  const a = new Uint8Array(8);
  new DataView(a.buffer).setBigUint64(0, BigInt(uint(n)));
  return a;
}
export function* segments(b: Uint8Array) {
  for (let i = 0; i < b.length;) {
    let j = Math.min(i + L, b.length);
    while ((b[j] & 192) === 128) j--;
    valid(j > i);
    yield b.subarray(i, j);
    i = j;
  }
}
export async function textHash(v: Json) {
  const w = typeof v === "string" ? null : (v as Dict);
  const text = w ? w.text : v;
  valid(typeof text === "string" && isWellFormed(text));
  const bytes = utf8.encode(text);
  let state: Uint8Array = w ? un64(w.before as string) : new Uint8Array(32);
  const length = w ? uint(w.length as number) : bytes.length;
  if (w)
    valid(
      uint(w.offset as number) + bytes.length === length &&
        (w.offset !== 0 || !state.some(Boolean)),
    );
  for (const part of segments(bytes)) state = await sha(state, part);
  return sha("t", u64(length), state);
}
export async function treeHash(
  shape: Shape,
  path: string,
  doc: Json,
): Promise<Uint8Array> {
  const node = spec(shape, path);
  valid(node, "undeclared " + path);
  if (node.kind === "list") {
    valid(Array.isArray(doc));
    return sha(
      "l",
      u64(doc.length),
      ...(await Promise.all(
        doc.map((v, i) => treeHash(shape, child(path, String(i)), v)),
      )),
    );
  }
  let own = doc;
  const entries: (string | Uint8Array)[] = [];
  if (node.kind !== "value") {
    valid(doc && typeof doc === "object" && !Array.isArray(doc));
    own = { ...doc };
    for (const k of Object.keys(doc).sort()) {
      const p = child(path, k);
      if (node.kind === "object" && !spec(shape, p)) continue;
      entries.push(jcs(k), await treeHash(shape, p, doc[k]));
      delete own[k];
    }
  }
  if (node.kind === "map") return sha("m", ...entries);
  own = await mapText(
    shape, path, own, async (v) => "#" + b64(await textHash(v)),
  );
  return sha(node.kind === "value" ? "v" : "o", jcs(own), ...entries);
}
