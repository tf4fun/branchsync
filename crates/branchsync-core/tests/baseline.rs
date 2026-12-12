use branchsync_core::*;
use serde_json::{Value, json};
use std::collections::HashMap;

fn vectors() -> Value {
    serde_json::from_str(include_str!(
        "../../../conformance/vectors/r4-baseline/protocol-r4-hash-vectors.json"
    ))
    .unwrap()
}
fn hex(hash: Hash) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn chains() {
    let data = vectors();
    assert_eq!(data["L"], L);
    for case in data["text"].as_array().unwrap() {
        let s = case["text"].as_str().unwrap();
        assert_eq!(case["length"], s.len());
        let mut state = [0; 32];
        let mut sizes = vec![];
        let mut hashes = vec![];
        for part in segments(s) {
            sizes.push(part.len());
            state = chain(state, part);
            hashes.push(hex(state));
        }
        assert_eq!(case["segments"], json!(sizes));
        assert_eq!(case["chain"], json!(hashes));
        assert_eq!(case["hash"], hex(text_hash(s.len(), [0; 32], s)));
    }
}
#[test]
fn windows() {
    for case in vectors()["windows"].as_array().unwrap() {
        let before = case["before"].as_str().unwrap();
        let state =
            std::array::from_fn(|i| u8::from_str_radix(&before[i * 2..i * 2 + 2], 16).unwrap());
        let s = case["text"].as_str().unwrap();
        let len = case["length"].as_u64().unwrap() as usize;
        assert_eq!(case["offset"], len - s.len());
        assert_eq!(case["hash"], hex(text_hash(len, state, s)));
    }
}

// Only this fixture adapter knows how to interpret legacy text locations.
#[derive(Default)]
struct Fixture(HashMap<String, (Kind, Vec<String>)>);
impl DomainShape for Fixture {
    fn id(&self) -> &str {
        "fixture"
    }
    fn kind(&self, p: &str) -> Option<Kind> {
        Some(self.0.get(p)?.0)
    }
    fn text_positions(&self, p: &str, _: &Value) -> Vec<String> {
        self.0[p].1.clone()
    }
}
impl Fixture {
    fn load(&mut self, p: &str, v: &Value) -> Value {
        let mut positions = vec![];
        let (kind, doc) = match v["kind"].as_str().unwrap() {
            "value" => {
                let doc = &v["value"];
                match v["rule"].as_str().unwrap() {
                    "none" => (),
                    "outputView" => positions.push("/text".into()),
                    "terminal" => positions.push("/output".into()),
                    "entry" => {
                        for key in ["/chunks", "/summary", "/call/content"] {
                            if let Some(a) = doc.pointer(key).and_then(Value::as_array) {
                                for (i, x) in a.iter().enumerate() {
                                    if x["content"]["type"] == "text" {
                                        positions.push(format!("{key}/{i}/content/text"))
                                    }
                                }
                            }
                        }
                    }
                    _ => panic!("unexpected fixture"),
                }
                (Kind::Value, doc.clone())
            }
            "list" => (
                Kind::List,
                Value::Array(
                    v["items"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .enumerate()
                        .map(|(i, item)| self.load(&child(p, &i.to_string()), item))
                        .collect(),
                ),
            ),
            k => {
                let mut doc = v.get("fields").cloned().unwrap_or(json!({}));
                for (key, x) in v["children"].as_object().unwrap() {
                    doc[key] = self.load(&child(p, key), x)
                }
                (
                    if k == "object" {
                        Kind::Object
                    } else {
                        Kind::Map
                    },
                    doc,
                )
            }
        };
        self.0.insert(p.into(), (kind, positions));
        doc
    }
}
#[test]
fn merkle() {
    let data = vectors();
    for case in data["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .chain(data["values"].as_array().unwrap())
    {
        let mut shape = Fixture::default();
        let mut node = case.get("node").unwrap_or(case).clone();
        if node.get("kind").is_none() {
            node["kind"] = json!("value")
        }
        let doc = shape.load("", &node);
        assert_eq!(
            case["hash"],
            hex(Tree::new(shape, doc).root.hash),
            "{}",
            case["name"]
        );
    }
}
#[test]
fn outcomes() {
    let data: Value = serde_json::from_str(include_str!(
        "../../../conformance/vectors/r4-baseline/protocol-r4-outcome-vectors.json"
    ))
    .unwrap();
    let cases = data["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 20);
    for case in cases {
        let t = &case["target"];
        let req = &case["request"];
        let head = |id: &Value, after: &Value| Head {
            id: id.as_str().unwrap().into(),
            after: after.as_str().map(String::from),
            kind: "fixture".into(),
            status: Status::Completed,
        };
        let target = Target {
            held_since: t["heldSince"].as_u64().unwrap_or(0),
            head: head(&t["op"], &Value::Null),
            ops: t["ops"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| Record {
                    head: head(&x["id"], &x["after"]),
                    rev: 1,
                })
                .collect(),
        };
        let instance = t["instance"].as_str().unwrap();
        let id = req["id"].as_str().unwrap();
        let query: Query = serde_json::from_value(req.clone()).unwrap();
        let result = outcome(instance, Some(&target), id, &query);
        let log = t["ops"].as_array().unwrap();
        let indexed = resolve_outcome(
            instance,
            Some(HeadRef {
                id: t["op"].as_str().unwrap(),
                held_since: target.held_since,
            }),
            log.iter().map(|x| EntryRef {
                id: x["id"].as_str().unwrap(),
                after: x["after"].as_str(),
            }),
            id,
            QueryRef {
                instance: &query.instance,
                expect: &query.expect,
                at: query.at,
            },
        );
        let expected = match result {
            Outcome::Admitted { record } => OutcomeIndex::Admitted {
                index: target
                    .ops
                    .iter()
                    .position(|r| std::ptr::eq(r, record))
                    .unwrap(),
            },
            Outcome::Open => OutcomeIndex::Open,
            Outcome::Superseded => OutcomeIndex::Superseded {
                by_index: log
                    .iter()
                    .position(|r| r["after"] == req["expect"])
                    .unwrap(),
            },
            Outcome::Unknown { reason } => OutcomeIndex::Unknown { reason },
        };
        assert_eq!(indexed, expected, "{}", case["name"]);
        let mut got = json!(result);
        if let Outcome::Admitted { record } = result {
            got["record"] = json!(record.head.id)
        }
        assert_eq!(case["expected"], got, "{}", case["name"]);
    }
}
