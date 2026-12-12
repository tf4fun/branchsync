use axum::{
    Router,
    body::{Body, BodyDataStream, to_bytes},
    http::Request,
    response::Response,
};
use branchsync_core::{AdmissionToken, DomainShape, Error, Kind, Targets, Tree, Write};
use branchsync_core::{Op, apply, random_id};
use branchsync_demo::reader;
use branchsync_server::{Domain, ReadPolicy, Server, StreamPolicy};
use futures::StreamExt;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

const OPS: &str = "/targets/books/B/ops";
const LATEST: &str = "/views/B/latest";

struct Lazy(Arc<Mutex<Vec<String>>>);
struct LazyShape;
impl DomainShape for LazyShape {
    fn id(&self) -> &str {
        "lazy"
    }
    fn kind(&self, p: &str) -> Option<Kind> {
        Some(if p.is_empty() { Kind::Map } else { Kind::Value })
    }
}
impl Domain for Lazy {
    type Shape = LazyShape;
    fn shape(&self) -> LazyShape {
        LazyShape
    }
    fn project(&self, _: &Targets) -> Value {
        let mut value = json!({});
        for event in self.0.lock().unwrap().iter() {
            value[&event[2..]] = json!(event.starts_with('+'));
        }
        value
    }
    fn on_follow(&self, p: &str) {
        self.0.lock().unwrap().push(format!("+{p}"));
    }
    fn on_unfollow(&self, p: &str) {
        self.0.lock().unwrap().push(format!("-{p}"));
    }
    fn validate(&self, _: &str, _: &Write, _: &Tree) -> Result<(), Error> {
        Err(Error::NotAllowed)
    }
    async fn run(_: Server<Self>, _: String, _: Write, _: AdmissionToken) {
        unreachable!()
    }
    fn action(&mut self, _: &mut Targets, _: &str, _: &str, _: Value) -> Result<(), Error> {
        Err(Error::NotAllowed)
    }
}

#[tokio::test]
async fn lazy_subscription_counts_and_body_drop() {
    let log = Arc::new(Mutex::new(Vec::new()));
    let server = Server::new(Lazy(log.clone()), Targets::default());
    let app = server.clone().router();
    assert_eq!(
        call(&app, "/stream?follow=/a&maxEvent=1", None)
            .await
            .status(),
        400
    );
    let mut first = stream(&app, "follow=/a&follow=/b").await;
    let second = stream(&app, "follow=/a").await;
    assert_eq!(
        frame(&mut first).await.1["changes"][0]["snapshot"]["node"]["v"],
        true
    );
    assert_eq!(*log.lock().unwrap(), ["+/a", "+/b"]);
    drop(first);
    assert_eq!(*log.lock().unwrap(), ["+/a", "+/b", "-/b"]);
    drop(second); // unpolled response body
    assert_eq!(*log.lock().unwrap(), ["+/a", "+/b", "-/b", "-/a"]);
    assert_eq!(
        server.current().root.document(None),
        json!({"a":false,"b":false})
    );
}

#[tokio::test]
async fn policies_negotiate_reads_streams_and_segments_independently() {
    let server = reader()
        .with_stream_policy(StreamPolicy {
            min_window: 4096,
            require_instance: false,
            queue_budget: 0,
        })
        .with_read_policy(ReadPolicy {
            min_window: 4096,
            require_instance: false,
            segments: true,
            nodes: false,
        });
    let app = server.clone().router();
    for p in [
        "/stream?follow=/books&window=/books:1",
        "/read?follow=/books&window=/books:1",
    ] {
        assert_eq!(call(&app, p, None).await.status(), 400);
    }
    let mut s = stream(&app, "follow=/books&window=/books:4096&have=/books:1").await;
    assert_eq!(frame(&mut s).await.1["changes"][0]["snapshot"]["base"], 1);
    assert_eq!(
        get(&app, "/read?follow=/books&have=/books:1").await["results"][0]["snapshot"]["base"],
        1
    );
    assert_eq!(call(&app, "/nodes/books", None).await.status(), 404);
    let segment = "/nodes/books/B/chapters/0/body/segments/0?at=1";
    assert_eq!(call(&app, segment, None).await.status(), 200);
    let disabled = server
        .with_read_policy(ReadPolicy {
            segments: false,
            ..Default::default()
        })
        .router();
    assert_eq!(call(&disabled, segment, None).await.status(), 404);
}
async fn call(app: &Router, path: &str, body: Option<Value>) -> Response {
    let req = Request::builder().uri(format!("/bs/v1{path}"));
    let req = match body {
        None => req.body(Body::empty()),
        Some(v) => req
            .method("POST")
            .header("content-type", "application/json")
            .body(Body::from(v.to_string())),
    };
    app.clone().oneshot(req.unwrap()).await.unwrap()
}
async fn raw(app: &Router, path: &str) -> String {
    let res = call(app, path, None).await;
    assert_eq!(res.status(), 200, "{path}");
    String::from_utf8(to_bytes(res.into_body(), 1 << 22).await.unwrap().to_vec()).unwrap()
}
async fn get(app: &Router, path: &str) -> Value {
    serde_json::from_str(&raw(app, path).await).unwrap()
}
async fn post(app: &Router, path: &str, v: Value) -> u16 {
    call(app, path, Some(v)).await.status().as_u16()
}
async fn stream(app: &Router, params: &str) -> BodyDataStream {
    let response = call(app, &format!("/stream?{params}"), None).await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["content-type"], "text/event-stream");
    response.into_body().into_data_stream()
}
async fn frame(s: &mut BodyDataStream) -> (String, Value) {
    let bytes = tokio::time::timeout(std::time::Duration::from_secs(3), s.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let raw = String::from_utf8(bytes.to_vec()).unwrap();
    assert!(raw.starts_with("data:") && raw.ends_with("\n\n"));
    assert_eq!(raw.matches('\n').count(), 2);
    let event = serde_json::from_str(&raw[5..raw.len() - 2]).unwrap();
    (raw, event)
}
fn order(raw: &str, keys: &[&str]) {
    let mut rest = raw;
    for k in keys {
        rest = rest
            .split_once(&format!("\"{k}\":"))
            .unwrap_or_else(|| panic!("missing {k}: {rest}"))
            .1
    }
}
async fn write(app: &Router, kind: &str, args: Value) -> Value {
    let head = get(app, "/nodes/books/B/op").await;
    json!({"id":random_id(),"expect":head["change"]["snapshot"]["node"]["v"]["id"],"kind":kind,"args":args})
}

#[tokio::test(start_paused = true)]
async fn d04_order_streaming_patch_and_quiet_checkpoint() {
    let app = reader().router();
    let mut s = stream(
        &app,
        &format!("follow={LATEST}&window={LATEST}:1&checkMs=1200&quietMs=15&profile=stream"),
    )
    .await;
    let (wire, first) = frame(&mut s).await;
    let fields = [
        "path", "snapshot", "base", "at", "hash", "node", "before", "length", "offset", "text",
    ];
    order(
        &wire,
        &["protocol", "schema", "instance", "limits", "rev", "changes"],
    );
    order(&wire, &fields);
    order(&raw(&app, "/nodes/views/B/latest?window=1").await, &fields);
    assert_eq!(first["limits"]["quietMs"], 15);
    assert_eq!(first["limits"]["profile"], "stream");
    let snap = &first["changes"][0]["snapshot"];
    let mut doc = snap["node"]["v"].clone();
    let w = write(&app, "summarize", json!({})).await;
    assert_eq!(post(&app, OPS, w).await, 202);
    let (raw, delta) = frame(&mut s).await;
    order(
        &raw,
        &[
            "rev", "changes", "path", "from", "ops", "op", "path", "text",
        ],
    );
    assert_eq!(delta["changes"][0]["from"], snap["at"]);
    let ops: Vec<Op> = serde_json::from_value(delta["changes"][0]["ops"].clone()).unwrap();
    apply(&mut doc, &ops).unwrap();
    let (raw, check) = frame(&mut s).await;
    order(&raw, &["rev", "check", "path", "at", "hash"]);
    assert_eq!(check["check"][0]["at"], delta["rev"]);
    let now = get(&app, "/nodes/views/B/latest?window=1").await;
    assert_eq!(now["change"]["snapshot"]["node"]["v"], doc);
    assert_eq!(check["check"][0]["hash"], now["change"]["snapshot"]["hash"]);
}
#[tokio::test(start_paused = true)]
async fn d03_exact_budget_and_escaped_overflow() {
    let app = reader().router();
    let p = "/books/B/chapters/1";
    let mut s = stream(&app, &format!("follow={p}&maxEvent=1024")).await;
    let (first, _) = frame(&mut s).await;
    assert!(first.len() <= 1024);
    let text = "\u{0001}".repeat(500);
    let w = write(&app, "edit", json!({"chapter":1,"text":text})).await;
    assert_eq!(post(&app, OPS, w).await, 202);
    let (wire, marker) = frame(&mut s).await;
    assert!(wire.len() <= 1024);
    assert!(marker["overflow"]["bytes"].as_u64().unwrap() > 3000);
    assert!(marker.get("changes").is_none());
    assert!(s.next().await.is_none());
    let mut full = stream(&app, &format!("follow={p}&maxEvent=9999")).await;
    let (raw, _) = frame(&mut full).await;
    let mut exact = stream(&app, &format!("follow={p}&maxEvent={}", raw.len())).await;
    assert_eq!(frame(&mut exact).await.0.len(), raw.len());
    let mut over = stream(&app, &format!("follow={p}&maxEvent={}", raw.len() - 1)).await;
    let (wire, marker) = frame(&mut over).await;
    assert!(wire.len() < raw.len());
    assert_eq!(marker["overflow"]["bytes"], raw.len());
    assert_eq!(marker["overflow"]["paths"][0]["path"], p);
    assert_eq!(marker["protocol"], "branchsync/1");
    assert!(over.next().await.is_none());
    let mut all = stream(
        &app,
        "follow=/books/B&follow=/views/B/latest&follow=/views/B/status&follow=/views/B/interaction&maxEvent=512",
    )
    .await;
    let (wire, marker) = frame(&mut all).await;
    assert!(wire.len() <= 512);
    assert_eq!(marker["overflow"]["all"], true);
    assert!(all.next().await.is_none());
}
#[tokio::test(start_paused = true)]
async fn continuous_checkpoint_and_slow_reader_recovery() {
    let app = reader().router();
    let mut s = stream(
        &app,
        "follow=/views/B/latest&checkMs=50&quietMs=500&profile=version",
    )
    .await;
    let (_, first) = frame(&mut s).await;
    assert_eq!(first["limits"]["profile"], "version");
    let w = write(&app, "read", json!({})).await;
    assert_eq!(post(&app, OPS, w).await, 202);
    let (_, a) = frame(&mut s).await;
    let (_, b) = frame(&mut s).await;
    assert_eq!(b["changes"][0]["from"], a["rev"]);
    let (_, check) = frame(&mut s).await;
    assert_eq!(check["check"][0]["at"], b["rev"]);
    for _ in 0..3 {
        tokio::time::advance(std::time::Duration::from_millis(35)).await;
        tokio::task::yield_now().await;
    }
    let (_, recovery) = frame(&mut s).await;
    assert_eq!(recovery["changes"][0]["snapshot"]["base"], b["rev"]);
    assert_eq!(recovery["changes"][0]["snapshot"]["at"], recovery["rev"]);
}
#[tokio::test]
async fn d07_conditional_batch_and_restart() {
    let app = reader().router();
    let first = get(&app, "/nodes/books/B/op").await;
    let snap = &first["change"]["snapshot"];
    let hash = snap["hash"].as_str().unwrap();
    let instance = first["instance"].as_str().unwrap();
    let batch=get(&app,&format!("/read?follow=/books/B/op&follow={LATEST}&hash=/books/B/op:{hash}&instance={instance}&have={LATEST}:1")).await;
    assert_eq!(batch["results"][0]["unchanged"], true);
    assert_eq!(batch["results"][1]["snapshot"]["node"]["same"], true);
    let wrong = get(
        &app,
        &format!(
            "/nodes/books/B/op?have=1&instance={instance}&hash={}",
            random_id()
        ),
    )
    .await;
    assert_eq!(wrong["change"]["snapshot"]["base"], Value::Null);
    assert!(wrong["change"]["snapshot"]["node"]["v"].is_object());
    let old = get(&app, &format!("/nodes/books/B/op?instance=old&hash={hash}")).await;
    assert_eq!(old["change"]["snapshot"], *snap);
    let single = get(&app, &format!("/nodes/books/B/op?hash={hash}")).await;
    assert_eq!(single["unchanged"], true);
}
#[tokio::test]
async fn parameters_prefix_and_segments() {
    let server = reader();
    let app = server.clone().router();
    for p in [
        "/stream?follow=/books&follow=/books/B",
        "/stream?follow=/books&maxEvent=511",
        "/nodes/books?window=0",
        "/read?follow=/books&have=/books:1",
        "/read?follow=/books&window=/views:1",
        "/stream?follow=/books&profile=bad",
    ] {
        assert_eq!(call(&app, p, None).await.status(), 400, "{p}");
    }
    assert_eq!(
        call(&app, "/nodes/books?maxResponse=32", None)
            .await
            .status(),
        413
    );
    let path = "/nodes/books/B/chapters/0/body/segments/0";
    let res = get(
        &app,
        &format!("{path}?at=1&instance={}", server.current().instance),
    )
    .await;
    assert!((4093..=4096).contains(&res["segment"].as_str().unwrap().len()));
    assert_eq!(
        call(&app, &format!("{path}?at=1&instance=old"), None)
            .await
            .status(),
        409
    );
    let custom = server.at("/custom");
    let req = Request::get("/custom/nodes/views/B/status")
        .body(Body::empty())
        .unwrap();
    assert_eq!(custom.oneshot(req).await.unwrap().status(), 200)
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn d08_racing_writes_and_outcomes() {
    let server = reader();
    let app = server.clone().router();
    let t = server.current();
    let at = t.get("/books/B/op").unwrap().srev;
    let a = write(&app, "edit", json!({"text":"new","confirm":true})).await;
    let mut b = a.clone();
    b["id"] = json!(random_id());
    let query = |w: &Value| {
        format!(
            "{OPS}/{}?expect={}&instance={}&at={at}",
            w["id"].as_str().unwrap(),
            w["expect"].as_str().unwrap(),
            t.instance
        )
    };
    assert_eq!(get(&app, &query(&a)).await["outcome"], "open");
    let barrier = std::sync::Arc::new(tokio::sync::Barrier::new(2));
    let race = |w: Value| {
        let app = app.clone();
        let barrier = barrier.clone();
        tokio::spawn(async move {
            barrier.wait().await;
            post(&app, OPS, w).await
        })
    };
    let (x, y) = tokio::join!(race(a.clone()), race(b.clone()));
    let (winner, loser) = match (x.unwrap(), y.unwrap()) {
        (202, 409) => (a, b),
        (409, 202) => (b, a),
        other => panic!("{other:?}"),
    };
    assert_eq!(post(&app, OPS, winner.clone()).await, 202);
    assert_eq!(get(&app, &query(&winner)).await["outcome"], "admitted");
    assert_eq!(get(&app, &query(&loser)).await["outcome"], "superseded");
    assert_eq!(
        get(&app, &query(&winner).replace(&t.instance, "old")).await["reason"],
        "restarted"
    );
    assert_eq!(
        get(&app, "/nodes/books/B/ops").await["change"]["snapshot"]["node"]["l"],
        1
    );
    assert_eq!(
        get(&app, "/nodes/views/B/interaction").await["change"]["snapshot"]["node"]["v"]["actionable"],
        true
    );
    assert_eq!(
        post(
            &app,
            "/targets/books/B/actions/answer",
            json!({"expect":winner["id"],"answer":"yes"})
        )
        .await,
        200
    );
    assert_eq!(
        get(&app, &query(&winner)).await["record"]["status"],
        "completed"
    );
    assert_eq!(
        get(&app, "/nodes/books/B/chapters/0").await["change"]["snapshot"]["node"]["v"]["body"],
        "new"
    );
}
#[tokio::test(start_paused = true)]
async fn cancel_and_advance_preserve_head_cas() {
    let app = reader().router();
    let w = write(&app, "read", json!({})).await;
    assert_eq!(post(&app, OPS, w.clone()).await, 202);
    let cancel = "/targets/books/B/actions/cancel";
    assert_eq!(post(&app, cancel, json!({"expect":w["expect"]})).await, 409);
    assert_eq!(post(&app, cancel, json!({"expect":w["id"]})).await, 200);
    let next = write(&app, "advance", json!({})).await;
    assert_eq!(next["expect"], w["id"]);
    assert_eq!(post(&app, OPS, next).await, 202);
    tokio::task::yield_now().await;
    let progress = get(&app, "/nodes/books/B/progress").await;
    assert_eq!(progress["change"]["snapshot"]["node"]["v"]["chapter"], 1);
    let ops = get(&app, "/nodes/books/B/ops").await;
    assert_eq!(
        ops["change"]["snapshot"]["node"]["c"]["0"]["v"]["status"],
        "cancelled"
    );
    assert_eq!(
        get(&app, "/nodes/views/B/latest").await["change"]["snapshot"]["node"]["v"]["text"],
        ""
    );
}
