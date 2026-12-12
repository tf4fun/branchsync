import { type Change, type Check, type Query, params, valid } from "#client/wire";
export async function request<T>(url: string, body?: unknown): Promise<T> {
  const r = await fetch(
    url,
    body === undefined
      ? {}
      : {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(body),
        },
  );
  if (!r.ok)
    throw Object.assign(Error(`HTTP ${r.status}: ${await r.text()}`), {
      status: r.status,
    });
  return r.json();
}
export function urlPath(path: string) {
  return path
    .split("/")
    .map((k) => {
      valid(k !== "." && k !== "..");
      return encodeURIComponent(k);
    })
    .join("/");
}
export function read(base: string, q: Query) {
  return request<{
    instance: string;
    rev: number;
    results: (Change | (Check & { unchanged: true }))[];
  }>(`${base}/read?${params(q)}`);
}
export function segment(
  base: string,
  path: string,
  index: number,
  instance: string,
  at: number,
) {
  return request<{ before: string; segment: string }>(
    `${base}/nodes${urlPath(path)}/segments/${index}?${new URLSearchParams({ instance, at: String(at) })}`,
  );
}
