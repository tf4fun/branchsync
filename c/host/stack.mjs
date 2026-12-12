import { readFileSync, readdirSync } from "node:fs";
// GCC reports frames after inlining. Sum the longest protocol call path.
const frames = new Map(),
  edges = new Map();
for (const f of readdirSync("build").filter((x) => x.endsWith(".ci"))) {
  for (const line of readFileSync("build/" + f, "utf8").split("\n")) {
    const frame = line.match(
      /^node: .*title: "([^"]+)".*\\n(\d+) bytes \(static\)/,
    );
    if (frame) frames.set(frame[1], Number(frame[2]));
    if (line.includes("bytes (dynamic")) throw Error(line);
    const edge = line.match(
      /^edge: .*sourcename: "([^"]+)" targetname: "([^"]+)"/,
    );
    if (edge)
      edges.set(edge[1], new Set([...(edges.get(edge[1]) ?? []), edge[2]]));
  }
}
function stack(fn) {
  if (!frames.has(fn)) {
    if (fn.startsWith("bs_") || fn.includes(":"))
      throw Error("missing frame " + fn);
    return 0; // outside protocol (libc)
  }
  return frames.get(fn) + Math.max(0, ...[...(edges.get(fn) ?? [])].map(stack));
}
if (!edges.has("bs_feed")) throw Error("no GCC callgraph");
console.log(
  "#define BS_STACK_BOUND",
  Math.max(...[...frames.keys()].map(stack)),
);
