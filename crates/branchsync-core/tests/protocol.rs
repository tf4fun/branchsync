use branchsync_core::*;
use serde_json::{Value, json};

struct Shape;
impl DomainShape for Shape {
    fn id(&self) -> &str {
        "test"
    }
    fn kind(&self, p: &str) -> Option<Kind> {
        Some(match p {
            "" => Kind::Map,
            "/items" => Kind::List,
            _ => Kind::Value,
        })
    }
    fn text_positions(&self, p: &str, _: &Value) -> Vec<String> {
        if p == "/story" {
            vec!["/body".into()]
        } else {
            vec![]
        }
    }
}
#[test]
fn indexed_utf8_boundaries_match_streaming_windows() {
    let mut text = String::new();
    let mut index = TextChain::default();
    for suffix in ["", &"x".repeat(L - 2), "🦀", &"你".repeat(9 * L), "abc"] {
        text.push_str(suffix);
        index.extend(&text);
        assert_eq!(index.hash(), text_hash(text.len(), [0; 32], &text));
        let mut end = 0;
        let mut state = [0; 32];
        for (i, s) in segments(&text).enumerate() {
            assert_eq!(index.segment(i), Some((end, end + s.len(), state)));
            assert_eq!(index.before(end), Some(state));
            for bytes in [text.len() - end, text.len() - end + 1] {
                assert_eq!(
                    json!(index.window(&text, bytes)),
                    json!(Window::new(&text, bytes))
                );
            }
            end += s.len();
            state = chain(state, s);
        }
        assert_eq!(index.before(end), Some(state));
        assert_eq!(index.segment(index.segment_count()), None);
    }
    index.update(&text, "new");
    assert_eq!(index.hash(), text_hash(3, [0; 32], "new"));
    assert_eq!(index.before(1), None);
}

#[test]
fn canonical_numbers_and_keys() {
    let input = json!({"😀":[-0.0,1e-7,1e-6,1e21,9007199254740993u64],"\u{ffff}":"\n"});
    assert_eq!(
        jcs(&input),
        r#"{"😀":[0,1e-7,0.000001,1e+21,9007199254740992],"￿":"\n"}"#
    );
}
#[test]
fn d01_trim_is_atomic() {
    let original = json!({"a/b~":"你🙂abc","items":[1,2,3]});
    for count in [1, 4, 6, 11] {
        let mut doc = original.clone();
        let ops = [
            Op::Trim {
                path: "/items".into(),
                count: 1,
            },
            Op::Trim {
                path: "/a~1b~0".into(),
                count,
            },
        ];
        assert!(apply(&mut doc, &ops).is_err());
        assert_eq!(doc, original)
    }
    let expected = json!({"a/b~":"abc","items":[2,3]});
    let mut doc = original;
    let ops = diff(&doc, &expected);
    assert_eq!(
        json!(ops)[0],
        json!({"op":"trim","path":"/a~1b~0","count":7})
    );
    apply(&mut doc, &ops).unwrap();
    assert_eq!(doc, expected);
    assert!(tokens("/bad~2").is_none());
}
#[test]
fn all_patch_forms_roundtrip() {
    let mut v = json!({"k":[1],"s":"a","gone":true});
    let to = json!({"k":[1,null],"s":"abc","new":7});
    let ops: Vec<Op> = serde_json::from_value(json!(diff(&v, &to))).unwrap();
    apply(&mut v, &ops).unwrap();
    assert_eq!(v, to)
}
#[test]
fn d02_window_hash_and_rolling_patch() {
    let a = "你".repeat(2730);
    let b = format!("{a}{}", "🙂".repeat(70));
    let first = Tree::new(Shape, json!({"story":{"body":a}}));
    let second = first.commit(json!({"story":{"body":b}})).unwrap();
    for n in [1, 128, 256] {
        let w = Window::new(&b, n);
        assert_eq!(w.offset, 8190);
        assert!((n..n + L).contains(&w.text.len()));
        assert_eq!(w.hash(), Some(text_hash(b.len(), [0; 32], &b)));
        let mut doc = first.root.document(Some(n));
        let ops = second.root.changes_from(&first.root, Some(n));
        assert_eq!(
            json!(ops)[2],
            json!({"op":"trim","path":"/story/body/text","count":4095})
        );
        apply(&mut doc, &ops).unwrap();
        assert_eq!(doc, second.root.document(Some(n)));
        let changed = second.commit(json!({"story":{"body":"edited"}})).unwrap();
        let ops = changed.root.changes_from(&second.root, Some(n));
        assert!(matches!(&ops[..],[Op::Set{path,..}] if path=="/story/body"));
    }
}
#[test]
fn versions_delta_same_and_recreation() {
    let v = json!({"items":[1,2,3],"stable":true,"gone":null});
    let t = Tree::new(Shape, v.clone());
    assert!(t.commit(v.clone()).is_none());
    let u = t.commit(json!({"items":[2,3],"stable":true})).unwrap();
    assert_eq!(u.get("/stable").unwrap().srev, 1);
    assert_eq!(u.get("/items/0").unwrap().rev, 2);
    let delta = json!(u.root.snapshot(Some(1), None));
    assert_eq!(
        delta["node"],
        json!({"m":["items","stable"],"c":{"items":{"l":2,"c":{"0":{"v":2},"1":{"v":3}}}}})
    );
    assert_eq!(
        json!(u.root.snapshot(Some(2), None))["node"],
        json!({"same":true})
    );
    let again = u.commit(v).unwrap();
    assert_eq!(again.root.hash, t.root.hash);
    assert_eq!(again.get("/gone").unwrap().rev, 3);
}
#[test]
fn segment_freshness_tracks_each_boundary() {
    let a = "a".repeat(L + 1);
    let t = Tree::new(Shape, json!({"story":{"body":a}}));
    let u = t
        .commit(json!({"story":{"body":format!("{a}你")}}))
        .unwrap();
    let p = "/story/body";
    assert_eq!(u.segment(p, 0, &t.instance, 1).unwrap().segment.len(), L);
    assert_eq!(
        u.segment(p, 1, &t.instance, 1).unwrap_err(),
        SegmentError::Stale
    );
    assert_eq!(u.segment(p, 1, &t.instance, 2).unwrap().segment, "a你");
    assert_eq!(u.segment(p, 0, "old", 2).unwrap_err(), SegmentError::Stale);
    assert_eq!(
        u.segment(p, 0, &t.instance, 3).unwrap_err(),
        SegmentError::Future
    );
    let v = u.commit(json!({"story":{"body":"replacement"}})).unwrap();
    assert_eq!(
        v.segment(p, 0, &t.instance, 2).unwrap_err(),
        SegmentError::Stale
    );
}
fn request(t: &Targets, p: &str) -> Write {
    Write {
        id: random_id(),
        expect: t.get(p).unwrap().head.id.clone(),
        kind: "go".into(),
        args: Value::Null,
    }
}
#[test]
fn d08_older_op_srev_is_a_lifecycle_witness() {
    let mut t = Targets::default();
    t.install("", 1);
    let w = request(&t, "");
    let first = Tree::new(Shape, json!({"op":{"id":w.expect},"progress":0}));
    let observed = first
        .commit(json!({"op":{"id":w.expect},"progress":1}))
        .unwrap();
    let op_at = observed.get("/op").unwrap().srev;
    assert!(op_at < observed.root.srev);
    t.admit("", &w, 3).unwrap();
    for at in [op_at, observed.root.srev] {
        let q = Query {
            instance: observed.instance.clone(),
            expect: w.expect.clone(),
            at,
        };
        assert!(matches!(
            outcome(&observed.instance, t.get(""), &w.id, &q),
            Outcome::Admitted { .. }
        ));
    }
}
#[test]
fn occupation_is_atomic_and_idempotent() {
    let mut targets = Targets::default();
    for p in ["a", "b", "c"] {
        targets.install(p, 1)
    }
    let a = request(&targets, "a");
    let b = request(&targets, "b");
    let c = request(&targets, "c");
    let plan = || {
        Ok(AdmissionPlan {
            records: ["b".to_owned()].into(),
            ..Default::default()
        })
    };
    assert_eq!(
        targets.admit_with("a", &a, 2, plan, || Err(Error::Invalid)),
        Err(Error::Invalid)
    );
    let token = targets
        .admit_with("a", &a, 2, plan, || Ok(()))
        .unwrap()
        .unwrap();
    assert_eq!(
        targets.admit_with("a", &a, 3, || panic!(), || panic!()),
        Ok(None)
    );
    assert_eq!(
        targets.admit_with("c", &c, 3, plan, || panic!()),
        Err(Error::NotAllowed)
    );
    assert_eq!(targets.get("c").unwrap().head.id, c.expect);
    targets.finish(&token, Status::Completed);
    let second = &targets.get("b").unwrap().head;
    assert_eq!(second.status, Status::Completed);
    assert_eq!(second.after, Some(b.expect));
    assert_eq!(second.id, a.id);
}
#[test]
fn bounded_outcome_history_and_release() {
    let mut t = Targets::default();
    t.install("a", 7);
    let q = Query {
        instance: "i".into(),
        expect: request(&t, "a").expect,
        at: 7,
    };
    for i in 0..=K {
        let w = request(&t, "a");
        let token = t.admit("a", &w, 8 + i as u64).unwrap().unwrap();
        t.finish(&token, Status::Completed);
    }
    assert_eq!(t.get("a").unwrap().ops.len(), 64);
    assert!(matches!(
        outcome("i", t.get("a"), "x", &q),
        Outcome::Unknown { reason: "expired" }
    ));
    t.release("a");
    assert!(matches!(
        outcome("i", t.get("a"), "x", &q),
        Outcome::Unknown { reason: "released" }
    ));
    t.install("a", 100);
    assert!(matches!(
        outcome("i", t.get("a"), "x", &q),
        Outcome::Unknown { reason: "released" }
    ));
}

#[test]
fn fork_then_delete_and_same_id_isolation() {
    let mut t = Targets::default();
    for p in ["global", "source", "other"] {
        t.install(p, 1);
    }
    let global = request(&t, "global");
    let mut fork = request(&t, "source");
    fork.kind = "fork".into();
    let guard = |expect: String| {
        Ok(AdmissionPlan {
            locks: [("global".into(), Some(expect))].into(),
            ..Default::default()
        })
    };
    assert_eq!(
        t.admit_with("source", &fork, 2, || guard(random_id()), || panic!()),
        Err(Error::Stale)
    );
    let lease = t
        .admit_with(
            "source",
            &fork,
            2,
            || guard(global.expect.clone()),
            || Ok(()),
        )
        .unwrap()
        .unwrap();
    assert_eq!(t.admit("global", &global, 3), Err(Error::NotAllowed));
    assert_eq!(t.get("global").unwrap().head.id, global.expect);
    assert!(t.get("global").unwrap().ops.is_empty());
    assert_eq!(t.get("source").unwrap().ops.len(), 1);
    let mut other = request(&t, "other");
    other.id.clone_from(&fork.id);
    let independent = t.admit("other", &other, 3).unwrap().unwrap();
    t.finish(&lease, Status::Completed);
    assert_eq!(t.get("other").unwrap().head.status, Status::Running);
    assert_eq!(t.get("source").unwrap().head.status, Status::Completed);
    assert!(t.get("global").unwrap().ops.is_empty());
    let mut delete = request(&t, "source");
    delete.kind = "delete".into();
    let both = t
        .admit_with(
            "source",
            &delete,
            4,
            || {
                Ok(AdmissionPlan {
                    records: ["global".into()].into(),
                    ..Default::default()
                })
            },
            || Ok(()),
        )
        .unwrap()
        .unwrap();
    t.finish(&lease, Status::Failed);
    for p in ["global", "source"] {
        assert_eq!(t.token(p), Some(&both));
        assert_eq!(t.get(p).unwrap().head.id, delete.id);
    }
    t.finish(&both, Status::Cancelled);
    for p in ["global", "source"] {
        let target = t.get(p).unwrap();
        assert_eq!(target.head.status, Status::Cancelled);
        assert_eq!(target.ops.back().unwrap().head.status, Status::Cancelled);
    }
    t.install("other", 5);
    other.expect = request(&t, "other").expect;
    let replacement = t.admit("other", &other, 6).unwrap().unwrap();
    t.finish(&independent, Status::Failed);
    assert_eq!(t.token("other"), Some(&replacement));
}

#[test]
fn sparse_commit_shares_whole_subtrees_and_skips_shape_work() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    struct Count(Arc<AtomicUsize>);
    impl DomainShape for Count {
        fn id(&self) -> &str {
            "count"
        }
        fn kind(&self, path: &str) -> Option<Kind> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Shape.kind(path)
        }
    }
    let count = Arc::new(AtomicUsize::new(0));
    let mut doc = json!({"items": (0..4096).collect::<Vec<_>>(), "tick": 1});
    let first = Tree::new(Count(count.clone()), doc.clone());
    count.store(0, Ordering::Relaxed);
    doc["tick"] = json!(2);
    let next = first.commit(doc.clone()).unwrap();
    assert!(std::ptr::eq(
        first.get("/items").unwrap(),
        next.get("/items").unwrap()
    ));
    assert!(count.load(Ordering::Relaxed) <= 2);
    assert_eq!(next.root.hash, Tree::new(Shape, doc).root.hash);
}
