use branchsync_core::{wire::End, *};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Shape;
impl DomainShape for Shape {
    fn id(&self) -> &str {
        "test"
    }
    fn kind(&self, p: &str) -> Option<Kind> {
        Some(if p.is_empty() { Kind::Map } else { Kind::Value })
    }
    fn text_positions(&self, p: &str, _: &Value) -> Vec<String> {
        if p.is_empty() {
            vec![]
        } else {
            vec![String::new()]
        }
    }
}
fn subscriber(tree: Arc<Tree>, budget: usize) -> Subscriber {
    Subscriber::new(
        tree,
        vec![
            Selection {
                path: "/a".into(),
                window: Some(1),
                ..Default::default()
            },
            Selection {
                path: "/b".into(),
                ..Default::default()
            },
        ],
        Pacer::default(),
        budget,
    )
}
fn take(s: &mut Subscriber) -> Value {
    let d = s.pop().unwrap();
    json!({"first":d.first, "rev":d.rev, "body":d.update.body()})
}

#[test]
fn deadlines_are_local_and_bounded() {
    let mut pacer = Pacer::default();
    let at = |ms| Duration::from_millis(ms);
    let t = Instant::now();
    pacer.changed("a", t);
    pacer.changed("b", t + at(300));
    assert_eq!(pacer.deadline(), Some(t + at(500)));
    assert_eq!(pacer.due(t + at(500)), ["a"]);
    for ms in [700, 1100, 1500, 1900, 2200] {
        pacer.changed("b", t + at(ms));
    }
    assert_eq!(pacer.deadline(), Some(t + at(2300)));
    pacer.changed("a", t + at(2200));
    pacer.settled("a");
    assert_eq!(pacer.due(t + at(2300)), ["b"]);
    assert!(pacer.deadline().is_none());
}

#[test]
fn windows_and_recovery_use_real_path_versions() {
    let text = "x".repeat(L + 1);
    let t = Arc::new(Tree::new(Shape, json!({"a":text, "b":text})));
    let now = Instant::now();
    let mut s = subscriber(t.clone(), usize::MAX);
    let first = take(&mut s);
    let changes = &first["body"]["changes"];
    assert_eq!(changes[0]["snapshot"]["node"]["v"]["text"], "x");
    assert_eq!(changes[1]["snapshot"]["node"]["v"], text);
    let second = Arc::new(t.commit(json!({"a":"two","b":text})).unwrap());
    s.publish(second.clone(), now);
    let third = Arc::new(second.commit(json!({"a":"two","b":"three"})).unwrap());
    s.publish(third.clone(), now + Duration::from_millis(300));
    s.checkpoints(now + Duration::from_millis(500));
    assert!(s.queued_bytes() > 0);
    assert_eq!(take(&mut s)["body"]["changes"][0]["from"], 1);
    assert_eq!(take(&mut s)["body"]["changes"][0]["from"], 1);
    let check = take(&mut s);
    assert_eq!(check["body"]["check"].as_array().unwrap().len(), 1);
    assert_eq!(check["body"]["check"][0]["at"], 2);
    let fourth = third.commit(json!({"a":"two","b":"four"})).unwrap();
    let fifth = fourth
        .commit(json!({"a":"two","b":"four","c":"five"}))
        .unwrap();
    s.publish(Arc::new(fifth), now + Duration::from_millis(600));
    let event = take(&mut s);
    assert_eq!(event["rev"], 5);
    let snap = &event["body"]["changes"][0]["snapshot"];
    assert_eq!(snap["at"], 4);
    assert_eq!(snap["base"], 3);
    assert!(s.deadline().is_none());
}

#[test]
fn budget_recovers_from_written_base_and_retains_final_end_once() {
    let tree = Arc::new(Tree::new(Shape, json!({"a":"a","b":"b"})));
    let mut s = subscriber(tree.clone(), 300);
    let now = Instant::now();
    let second = Arc::new(tree.commit(json!({"a":"two","b":"b"})).unwrap());
    s.publish(second.clone(), now);
    s.coalesce();
    let first = take(&mut s);
    assert_eq!(first["first"], true);
    assert_eq!(first["rev"], 2);
    let third = Arc::new(second.commit(json!({"a":"three"})).unwrap());
    s.publish_ended(
        third.clone(),
        now,
        &[(
            "/b".into(),
            End {
                reason: "replaced",
                r#final: true,
            },
        )]
        .into(),
    );
    let fourth = Arc::new(
        third
            .commit(json!({"a":"x".repeat(1000),"b":"back"}))
            .unwrap(),
    );
    s.publish(fourth, now);
    assert_eq!(s.queued_bytes(), 0);
    assert!(s.deadline().is_none());
    let recovery = take(&mut s);
    let changes = &recovery["body"]["changes"];
    assert_eq!(changes[0]["snapshot"]["base"], 2);
    assert_eq!(changes[0]["snapshot"]["at"], 4);
    assert_eq!(changes[1]["end"], json!({"reason":"replaced","final":true}));
    assert!(s.pop().is_none());
    s.coalesce();
    assert_eq!(take(&mut s)["body"]["changes"].as_array().unwrap().len(), 1);
}
