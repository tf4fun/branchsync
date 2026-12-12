import { type Json, valid } from "#client/wire";
export interface Spec {
  kind: "object" | "map" | "list" | "value";
  text?: string[];
  children?: string[];
  readonly?: boolean;
  schema?: string;
}
export interface Shape {
  id: string;
  nodes: Record<string, Spec>;
  /** Relative pointers in the node's own fields, for both full and windowed values. */
  textPositions?(path: string, value: Json): readonly string[];
}
export function textPositions(shape: Shape, path: string, value: Json) {
  return shape.textPositions?.(path, value) ?? spec(shape, path)?.text ?? [];
}
export function spec(shape: Shape, path: string) {
  if (Object.hasOwn(shape.nodes, path)) return shape.nodes[path];
  const keys = path.split("/");
  for (const [pattern, s] of Object.entries(shape.nodes)) {
    const parts = pattern.split("/");
    if (
      parts.length === keys.length &&
      parts.every((p, i) =>
        p === "{index}"
          ? /^(0|[1-9]\d*)$/.test(keys[i])
          : /^\{.+\}$/.test(p)
            ? !!keys[i]
            : p === keys[i],
      )
    )
      return s;
  }
  return undefined;
}
export function child(p: string, k: string) {
  return p + "/" + k.replaceAll("~", "~0").replaceAll("/", "~1");
}
export function tokens(p: string) {
  if (p === "") return [];
  valid(p.startsWith("/") && !/~(?![01])/.test(p));
  return p
    .slice(1)
    .split("/")
    .map((k) => k.replaceAll("~1", "/").replaceAll("~0", "~"));
}
