import { b64 } from "#client/digest";
import { request, urlPath } from "#client/read";
import type { Evidence, Outcome } from "#client/outcome";
import type { Dict } from "#client/wire";
export function randomId() {
  return b64(crypto.getRandomValues(new Uint8Array(16)));
}
export function write(
  base: string,
  target: string,
  w: { id: string; expect: string; kind: string; args: Dict },
) {
  return request<{ op: string }>(`${base}/targets${urlPath(target)}/ops`, w);
}
export function action(
  base: string,
  target: string,
  name: string,
  args: Dict & { expect: string },
) {
  return request<{ ok: true }>(
    `${base}/targets${urlPath(target)}/actions/${encodeURIComponent(name)}`,
    args,
  );
}
export function resolve(
  base: string,
  target: string,
  { id, expect, instance, at }: Evidence,
) {
  return request<Outcome<Dict>>(
    `${base}/targets${urlPath(target)}/ops/${encodeURIComponent(id)}?${new URLSearchParams({ expect, instance, at: String(at) })}`,
  );
}
