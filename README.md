# BranchSync v1

Partial replication and serialized writes for a single authoritative state tree.
Rust 2024 workspace, in-memory Reader example, no external service required.

```sh
cargo run -p branchsync-demo -- 127.0.0.1:8080
```

In a second shell, follow a text window and the operation head:

```sh
base=http://127.0.0.1:8080/bs/v1
curl -N "$base/stream?follow=/views/B/latest&follow=/books/B/op&window=/views/B/latest:128&profile=stream&maxEvent=8192"
```

Submit a deterministic summary from another shell (Python 3 and curl):

```sh
base=http://127.0.0.1:8080/bs/v1
expect=$(curl -fsS "$base/nodes/books/B/op" | python3 -c 'import json,sys; print(json.load(sys.stdin)["change"]["snapshot"]["node"]["v"]["id"])')
id=$(python3 -c 'import secrets; print(secrets.token_urlsafe(16))')
curl -i "$base/targets/books/B/ops" -H 'Content-Type: application/json' \
  -d "{\"id\":\"$id\",\"expect\":\"$expect\",\"kind\":\"summarize\",\"args\":{}}"
```

`202` means admitted. Save `instance` and `snapshot.at` from the original head read.
If the reply is lost, query `GET /targets/books/B/ops/{id}?expect=…&instance=…&at=…`.
Use the observed `srev` of `/books/B` **or** `/books/B/op`. Only `open` permits
retrying the identical request. Observe `admitted`, start a fresh request after
`superseded`, and resolve `unknown` manually. IDs must be fresh random 128-bit
base64url strings without padding.

## Architecture

- `branchsync-core`: `DomainShape` maps JSON Pointers to node kinds and text
  positions. `Tree::commit` shares unchanged subtrees via `Arc`. Snapshots prune
  unchanged descendants; Merkle hashes use JCS and full chained text digests.
  A window of `N` bytes includes complete trailing segments, so can contain up
  to `N + 4095` bytes.
- `Tree::from_spec` and `tree.commit_spec(&spec)` accept `Spec::Object`, `Map`,
  `List` and shared `Value(Arc<Value>)` leaves. A changed commit returns `true`;
  clone the tree first to keep an immutable prior root. Use `tree.get(path)`
  for node-local `partial` snapshots and `document` views.
- `TextChain` indexes UTF-8 segments and prefix hashes for constant-time
  `window_offset`, `before` and `segment` lookups. Use `extend` with the full
  text after a known append, or `update` for arbitrary edits. Trees cache this
  index for windows and revision-checked `read_segment` calls.
- `resolve_outcome` accepts a borrowed `HeadRef`, an iterator of `EntryRef`
  and the request ID plus `QueryRef` (or `&Query`). `OutcomeIndex` points into
  the original log in iteration order; `outcome` still returns borrowed records.
- `Targets::admit` handles one target. `admit_with` takes an `AdmissionPlan`:
  the primary and extra `records` receive heads and 64-entry logs; `locks`
  can guard additional paths with optional expected IDs without recording.
  Pass the resulting `AdmissionToken` to `finish` to release just that admission.
- Core `Subscriber` and `Pacer` run without an HTTP runtime. Publish immutable
  trees, service `deadline()` with `checkpoints`, and `pop` deliveries in order.
  Each path has its own window and checkpoint schedule. Skipped revisions and
  over-budget queues recover by snapshot; coalescing preserves pending ends.
- `branchsync-server`: implement `Domain` and mount `Server::router()` (default
  `/bs/v1`) or `Server::at(prefix)`. Projection, validation and admission share
  one critical section. Workers publish via `Server::update`. `Domain::on_follow`
  and `on_unfollow` run under that lock on the first and last stream for each
  path, including disconnects. The server reprojects after these hooks.
  `with_stream_policy(StreamPolicy)` and `with_read_policy(ReadPolicy)` set
  `min_window` (default 1) and `require_instance` (default true for `have`
  and segments), plus stream queue budget or individual node/segment routes.
  `maxEvent` counts the
  entire SSE frame; overflow ends the stream without advancing the replica.
- `branchsync-demo`: [Reader shape](examples/reader/shape.json). `read` and
  `summarize` stream the current or specified zero-based `chapter`. `advance`
  selects the next or specified chapter. `edit` takes `text`, optional `chapter`,
  `expectedHash` and `confirm`. With `confirm:true`, POST `{"expect":"…","answer":"yes"}`
  (or `"no"`) to `/targets/books/B/actions/answer`. To cancel, POST
  `{"expect":"…"}` to `/targets/books/B/actions/cancel`. Both use the running ID.

`GET /read?follow=/books/B/op&follow=/views/B/status` reads a single commit.
Use `hash=/path:H` for conditional reads, or `instance=I&have=/path:REV`
for delta recovery. On `/nodes/books/B/op`, use `hash=H` or `instance=I&have=REV`.
Clear cached conditions when changing representation. Page text with
`/nodes/books/B/chapters/0/body/segments/0?instance=I&at=REV`.

See [wire schemas](spec/schemas) and the [design proposal](spec/design-proposal.md).

## TypeScript client

[`@branchsync/client`](packages/client/src/index.ts) is dependency-free ESM
TypeScript. Use Node 24 or a browser build with Fetch, Web Crypto and UTF-8
encoders. For example, from the repository root with the demo running:

```ts
import { Replica } from "./packages/client/src/index.ts";
import shape from "./examples/reader/shape.json" with { type: "json" };

const base = "http://127.0.0.1:8080/bs/v1";
const path = "/views/B/latest";
const replica = new Replica(shape, "stream");
for await (const event of replica.follow(base, {
  follow: [path], window: { [path]: 128 }, maxEvent: 8192, checkMs: 500,
})) {
  const held = replica.paths.get(path);
  console.log(event.rev, held?.appliedVersion, held?.verifiedVersion, held?.doc);
}
```

For content-dependent text, implement `Shape.textPositions(path, value)` to
return relative JSON Pointers into the node's own fields, e.g.
`/chunks/2/content/text`. Enumerate the same locations for strings and
windows. Without the callback, hashing uses the static `spec.text` list.

`strict` (default) installs events atomically. `stream` invalidates a damaged
path and can display applied text before verification. Treat a delta as
confirmed only when `verifiedVersion === appliedVersion`. `follow` reconnects
with verified bases, retries up to three consecutive failures and throws
`Overflow` when the subscription must be resized. Pass an `AbortSignal` as
the third argument to stop. `read`, `segment`, `write`, `action` and `resolve`
use the same base URL; preserve the original `{id, expect, instance, at}` for
lost write replies.

## C99 device profile

The [C API](c/include/branchsync.h) accepts one byte per `bs_feed` call. Use
one static `bs_client_t` per connection. Call `bs_init` before feeding and
`bs_finish` at EOF. On failure discard provisional display data and request
a fresh snapshot. `overflow` ends the stream without advancing versions.
`versions[0..2]` track the primary text, operation head and status. The Reader
decoder supports one windowed `/views/B/latest` or `/books/B/chapters/N`,
plus `/books/B/op` and `/views/B/status`. It streams the fixed wire order
directly into SHA-256 and a 2048-byte UTF-8 display ring. Rolling windows
use the last four segment boundaries; use a small window (e.g. 128 or 256)
for continuous updates. Snapshot size is independent of ring capacity.

```sh
make -C c
curl -fsSN "$base/stream?follow=/views/B/latest&window=/views/B/latest:128&profile=stream&maxEvent=8192" \
  | head -n 2 | c/host/verify
```

Host verification enforces the ESP32-C3 protocol budget: static + heap
≤ 6144 B, incremental stack ≤ 2048 B, total ≤ 8192 B. The linker traps
`malloc`, `calloc` and `realloc` in protocol objects. `stackBoundBytes` sums
GCC frame sizes along the longest protocol call path. This is a host build
bound; transport, libc, RTOS and device drivers are outside the protocol.
For board replay with ESP-IDF installed, use the same trace on stdin:

```sh
cd c/esp-idf
idf.py set-target esp32c3
idf.py build flash monitor
```

The entry point checks static size at compile time. The default is the
portable SHA-256 implementation; `idf.py -DBS_MBEDTLS=ON build` selects
the optional ESP-IDF 5 / mbedTLS 3 software adapter.

## Verification

From the repository root (Rust 2024, Node 24, GNU make, GCC 14, uv):

```sh
set -e
cargo test --workspace
cargo build -p branchsync-demo
(cd packages/client && node --test)
make -C c test
node conformance/e2e.mjs
uv run --with jsonschema conformance/smoke.py
```

`node conformance/e2e.mjs` also works standalone: it builds the host verifier,
builds the demo binary if absent and starts temporary loopback servers.
S1–S7 cover local follow, equal full/window/device hashes, recovery, racing
CAS, running actions, conditional reads across restart and a 1 MiB escaped
snapshot plus overflow. The TS suite runs all 47 hash and 20 outcome cases;
`make -C c test` feeds the same 32 text/window and 20 outcome cases to C.
