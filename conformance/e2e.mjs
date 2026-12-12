import assert from "node:assert/strict";
import { execFileSync, spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { setTimeout as delay } from "node:timers/promises";
import { demo, root } from "./demo.mjs";
import shape from "../examples/reader/shape.json" with { type: "json" };
import {
  Replica,
  Gap,
  params,
  stream,
  read,
  write,
  randomId,
  action,
  resolve,
  utf8,
} from "../packages/client/src/index.ts";

execFileSync("make", ["-C", "c"], { cwd: root });
const verify = root + "c/host/verify";
const target = "/books/B",
  op = target + "/op",
  latest = "/views/B/latest",
  status = "/views/B/status",
  chapter = target + "/chapters/0";
const device = {
  follow: [latest, op, status],
  window: { [latest]: 128 },
  profile: "stream",
  maxEvent: 8192,
  checkMs: 120,
  quietMs: 60,
};
let server = await demo();
const signal = AbortSignal.timeout(30000);
const get = async (path) =>
  (await read(server.base, { follow: [path] })).results[0].snapshot;
const head = async () => (await get(op)).node.v;
const submit = async (kind, args = {}) =>
  write(server.base, target, {
    id: randomId(),
    expect: (await head()).id,
    kind,
    args,
  });
async function idle() {
  while (!signal.aborted) {
    const h = await head();
    if (h.status !== "running") return h;
    await delay(10);
  }
  throw Error("worker timeout");
}
function budget(m) {
  assert.equal(m.peakHeapBytes, 0);
  assert.equal(m.sizeofClient, m.peakStaticBytes);
  assert.ok(
    m.peakStaticBytes <= 6144 &&
      m.stackBoundBytes <= 2048 &&
      m.peakStaticBytes + m.stackBoundBytes <= 8192,
  );
}
// Pipe original HTTP body bytes, including framing, to the C process. The
// observer splits frames only to choose when to disconnect the test socket.
async function capture(q, until, ready) {
  const r = await fetch(`${server.base}/stream?${params(q)}`, { signal });
  assert.equal(r.status, 200);
  const child = spawn(verify, [], { stdio: ["pipe", "pipe", "inherit"] });
  const exit = once(child, "close");
  child.stdin.on("error", () => {}); // nonzero exit below includes the parser diagnostic
  let output = "",
    total = 0,
    wire = 0,
    max = 0;
  child.stdout.on("data", (b) => (output += b));
  let frames = 0;
  const observed = [];
  let last = 0;
  try {
    outer: for await (const chunk of r.body) {
      let start = 0;
      for (let i = 0; i < chunk.length; i++) {
        wire++;
        const end = last === 10 && chunk[i] === 10;
        last = chunk[i];
        if (!end && i !== chunk.length - 1) continue;
        const part = chunk.subarray(start, i + 1);
        start = i + 1;
        if (!child.stdin.write(part)) await once(child.stdin, "drain");
        if (ready) observed.push(part);
        total += part.length;
        if (!end) continue;
        max = Math.max(max, wire);
        wire = 0;
        if (++frames === 1) ready?.();
        const raw = Buffer.concat(observed).toString();
        observed.length = 0;
        if (raw.startsWith(":")) continue;
        if (until(frames, raw ? JSON.parse(raw.slice(5)) : null)) break outer;
      }
    }
  } finally {
    child.stdin.end();
  }
  const [code] = await exit;
  assert.equal(code, 0);
  const m = JSON.parse(output);
  budget(m);
  assert.equal(m.bytesReceived, total);
  assert.equal(m.maxWireEventBytes, max);
  return m;
}
async function connect(q) {
  const r = new Replica(shape, q.profile);
  const feed = stream(server.base, q, signal);
  const events = [];
  async function next() {
    const { value: e } = await feed.next();
    await r.apply(e);
    events.push(e);
    return e;
  }
  await next();
  return { r, events, next, feed };
}
async function through(c, rev) {
  for (;;) {
    const e = await c.next();
    if (
      e.check?.some((x) => x.path === latest && x.at === rev) ||
      e.changes?.some((x) => x.path === latest && x.snapshot?.at === rev)
    )
      break;
  }
  await c.feed.return();
  return c.r.paths.get(latest);
}
function replay(events, ok) {
  const input = events
    .map((e) => "data:" + JSON.stringify(e) + "\n\n")
    .join("");
  const r = spawnSync(verify, { input, encoding: "utf8" });
  assert.equal(r.status, ok ? 0 : 1, r.stderr);
  return JSON.parse(r.stdout);
}
try {
  // Full browser follows the entire book plus both public views without projection.
  const [full, small] = await Promise.all([
    connect({ follow: [target, latest, status], quietMs: 60, checkMs: 120 }),
    connect(device),
  ]);
  assert.ok(full.r.paths.get(target).doc.chapters[0].body.length > 1000);
  assert.deepEqual([...small.r.paths.keys()], device.follow);
  assert.ok(!JSON.stringify(small.events).includes("chapters"));
  assert.equal(small.r.paths.get(latest).doc.text.text, "");
  // Stop the C socket on the final checkpoint (a frame boundary).
  const ready = Promise.withResolvers();
  let completed = false;
  const live = capture(
    device,
    (n, e) => {
      if (
        n > 1 &&
        e.changes?.some(
          (c) =>
            c.path === op &&
            (c.snapshot?.node.v.status === "completed" ||
              c.ops?.some(
                (o) => o.path === "/status" && o.value === "completed",
              )),
        )
      )
        completed = true;
      return (
        completed &&
        (!!e.check || e.changes?.some((c) => c.path === latest && c.snapshot))
      );
    },
    ready.resolve,
  );
  await Promise.race([ready.promise, live]);
  console.log("S1 PASS local latest + op + status, no chapters");
  await submit("read");
  await idle();
  const final = await get(latest);
  const [a, b, m] = await Promise.all([
    through(full, final.at),
    through(small, final.at),
    live,
  ]);
  assert.equal(a.doc.text, full.r.paths.get(target).doc.chapters[0].body);
  assert.ok(b.doc.text.offset > 0 && a.doc.text.endsWith(b.doc.text.text));
  for (const h of [a, b, m]) {
    assert.equal(h.appliedVersion, final.at);
    assert.equal(h.verifiedVersion, final.at);
    assert.equal(h.hash ?? h.finalHash, final.hash);
  }
  console.log("S2 PASS full/window/C", m);

  const events = small.events;
  const i = events.findIndex((e) =>
    e.changes?.some((c) => c.path === latest && c.ops),
  );
  assert.ok(i > 0);
  const duplicate = [...events.slice(0, i + 1), ...events.slice(i)];
  assert.equal(replay(duplicate, true).finalHash, final.hash);
  const broken = structuredClone(events[i]);
  broken.changes.find((c) => c.path === latest).from += 100;
  const corrupted = structuredClone(events.at(-1));
  const bad =
    corrupted.check?.find((c) => c.path === latest) ??
    corrupted.changes.find((c) => c.path === latest).snapshot;
  bad.hash = "AAAAAAAAAAAAAAAAAAAAAA";
  replay([...events.slice(0, i), broken], false);
  replay([...events.slice(0, -1), corrupted], false);
  const tampered = structuredClone(events);
  const append = tampered[i].changes
    .find((c) => c.path === latest)
    .ops.find((o) => o.op === "append");
  append.text = "坏" + append.text.slice(1);
  replay(tampered, false);
  const cut = structuredClone(events);
  const trim = cut
    .flatMap((e) => e.changes ?? [])
    .flatMap((c) => c.ops ?? [])
    .find((o) => o.op === "trim");
  trim.count--;
  replay(cut, false);
  const repair = new Replica(shape, "stream");
  for (const e of events.slice(0, i)) await repair.apply(e);
  await assert.rejects(repair.apply(broken), Gap);
  assert.equal(repair.recovery().have[latest], 1);
  for (const e of duplicate.slice(i, -1)) await repair.apply(e);
  await assert.rejects(repair.apply(corrupted), /hash mismatch/);
  assert.equal(repair.recovery().have[latest], undefined);
  const resumed = repair.follow(server.base, device, signal);
  await resumed.next();
  await resumed.return();
  assert.equal(repair.paths.get(latest).hash, final.hash);
  const recovered = await capture(device, () => true);
  assert.equal(recovered.finalHash, final.hash);
  console.log(
    "S3 PASS duplicate, broken from, damaged checkpoint, fresh snapshot",
  );

  const expect = (await head()).id;
  const contenders = [randomId(), randomId()].map((id) => ({
    id,
    expect,
    kind: "edit",
    args: { text: "pending", confirm: true },
  }));
  const results = await Promise.allSettled(
    contenders.map((w) => write(server.base, target, w)),
  );
  assert.deepEqual(
    results.map((x) => x.reason?.status ?? 202).sort(),
    [202, 409],
  );
  const winner = results.find((x) => x.value).value.op;
  assert.equal((await head()).id, winner);
  console.log("S4 PASS concurrent CAS: 202 + 409");
  assert.equal((await head()).status, "running");
  await action(server.base, target, "cancel", { expect: winner });
  assert.equal((await head()).status, "cancelled");
  const edit = await submit("edit", { text: "confirmed🙂", confirm: true });
  assert.equal((await get("/views/B/interaction")).node.v.actionable, true);
  await action(server.base, target, "answer", {
    expect: edit.op,
    answer: "yes",
  });
  assert.equal((await head()).status, "completed");
  assert.equal((await get(chapter)).node.v.body, "confirmed🙂");
  console.log("S5 PASS running cancel + answer");

  const saved = await read(server.base, device);
  const hash = Object.fromEntries(
    saved.results.map((x) => [x.path, x.snapshot.hash]),
  );
  const wake = { ...device, instance: saved.instance, hash };
  await submit("edit", { text: "wake" });
  await idle();
  const awake = await read(server.base, wake);
  assert.equal(awake.instance, saved.instance);
  assert.deepEqual(
    awake.results.map((x) => !!x.unchanged),
    [true, false, true],
  );
  const evidence = {
    id: randomId(),
    expect: edit.op,
    instance: saved.instance,
    at: saved.results[1].snapshot.at,
  };
  assert.equal(
    (await resolve(server.base, target, evidence)).outcome,
    "superseded",
  );
  assert.deepEqual(await resolve(server.base, "/books/missing", evidence), {
    outcome: "unknown",
    reason: "released",
  });
  await server.stop();
  server = await demo();
  const restart = await read(server.base, wake);
  assert.notEqual(restart.instance, saved.instance);
  assert.ok(restart.results.every((x) => x.snapshot?.base === null));
  assert.deepEqual(await resolve(server.base, target, evidence), {
    outcome: "unknown",
    reason: "restarted",
  });
  console.log("S6 PASS conditional batch, released vs restarted");

  const unit = 'a"\\\n\0中🙂abcdefgh';
  const text = unit.repeat(Math.floor((1 << 20) / utf8.encode(unit).length));
  const big = text + "x".repeat((1 << 20) - utf8.encode(text).length);
  await submit("edit", { text: big });
  await idle();
  const q = {
    follow: [chapter],
    window: { [chapter]: 1 << 20 },
    profile: "stream",
  };
  const large = await capture({ ...q, maxEvent: 2 << 20 }, () => true);
  const overflow = await capture({ ...q, maxEvent: 512 }, () => true);
  const reference = await get(chapter);
  assert.equal(reference.node.v.body, big);
  assert.equal(large.finalHash, reference.hash);
  assert.equal(large.verifiedVersion, reference.at);
  assert.ok(large.maxWireEventBytes > 1.3 * (1 << 20));
  assert.equal(overflow.overflowCount, 1);
  assert.equal(overflow.appliedVersion, 0);
  assert.ok(overflow.maxWireEventBytes <= 512);
  assert.equal(large.peakStaticBytes, m.peakStaticBytes);
  assert.equal(overflow.peakStaticBytes, m.peakStaticBytes);
  const badID = structuredClone(events[0]);
  badID.instance = "x".repeat(1024);
  replay([badID], false);
  console.log("S7 PASS 1 MiB escaped + overflow", large, overflow);
} finally {
  await server.stop();
}
