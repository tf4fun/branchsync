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
  positions. `Tree::commit` builds one immutable revision. Snapshots prune
  unchanged descendants; Merkle hashes use JCS and full chained text digests.
  A window of `N` bytes includes complete trailing segments, so can contain up
  to `N + 4095` bytes. `Targets` handles admission and retains 64 records per target.
- `branchsync-server`: implement `Domain` and mount `Server::router()` (default
  `/bs/v1`) or `Server::at(prefix)`. Projection, validation and admission share
  one critical section. Workers publish via `Server::update`. Slow subscribers
  recover with snapshots from the last sent versions. `maxEvent` counts the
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

## Verification

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
# Optional real TCP + JSON Schema 2020-12 smoke test
cargo build -p branchsync-demo
uv run --with jsonschema conformance/smoke.py
```
