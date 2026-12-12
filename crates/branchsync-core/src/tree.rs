use crate::{wire::*, *};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Value,
    Object,
    Map,
    List,
}
pub trait DomainShape: Send + Sync + 'static {
    fn id(&self) -> &str;
    fn kind(&self, path: &str) -> Option<Kind>;
    fn text_positions(&self, _path: &str, _own: &Value) -> Vec<String> {
        vec![]
    }
}

pub struct Tree {
    pub instance: String,
    pub rev: u64,
    pub root: Arc<Node>,
    pub shape: Arc<dyn DomainShape>,
}
pub struct Node {
    pub rev: u64,
    pub srev: u64,
    pub hash: Hash,
    kind: Kind,
    own: Value,
    children: BTreeMap<String, Arc<Node>>,
    // One stamp per current segment, without retaining historical text.
    stamps: BTreeMap<String, Vec<u64>>,
}

impl Tree {
    pub fn new(shape: impl DomainShape, doc: Value) -> Self {
        Self {
            instance: random_id(),
            rev: 1,
            root: Node::build(&shape, "", doc, None, 1),
            shape: Arc::new(shape),
        }
    }
    /// Build an immutable commit; unchanged projections do not publish.
    pub fn commit(&self, doc: Value) -> Option<Self> {
        let rev = self.rev + 1;
        assert!(rev <= MAX_REV);
        let root = Node::build(self.shape.as_ref(), "", doc, Some(&self.root), rev);
        (root.srev == rev).then(|| Self {
            instance: self.instance.clone(),
            rev,
            root,
            shape: self.shape.clone(),
        })
    }
    pub fn get(&self, path: &str) -> Option<&Node> {
        tokens(path)?
            .iter()
            .try_fold(&self.root, |node, k| node.children.get(k))
            .map(Arc::as_ref)
    }
    pub fn segment(
        &self,
        path: &str,
        index: usize,
        instance: &str,
        at: u64,
    ) -> Result<Segment, SegmentError> {
        use SegmentError::*;
        if instance != self.instance {
            return Err(Stale);
        }
        if at > self.rev {
            return Err(Future);
        }
        let mut node = &self.root;
        let mut ptr = String::new();
        for k in tokens(path).ok_or(NotFound)? {
            if ptr.is_empty()
                && let Some(next) = node.children.get(&k)
            {
                node = next
            } else {
                ptr = child(&ptr, &k)
            }
        }
        let stamps = node.stamps.get(&ptr).ok_or(NotFound)?;
        if *stamps.get(index).ok_or(NotFound)? > at {
            return Err(Stale);
        }
        let mut parts = segments(node.own.pointer(&ptr).unwrap().as_str().unwrap());
        let before = parts.by_ref().take(index).fold([0; 32], chain);
        Ok(Segment {
            before: B64.encode(before),
            segment: parts.next().unwrap().into(),
        })
    }
}

#[derive(Serialize, Debug)]
pub struct Segment {
    pub before: String,
    pub segment: String,
}
#[derive(Debug, PartialEq)]
pub enum SegmentError {
    Stale,
    Future,
    NotFound,
}

impl Node {
    // Compare the incoming projection in place, without reconstructing the old
    // document. Shape and text positions are deterministic for a path/value.
    fn matches(&self, doc: &Value) -> bool {
        match self.kind {
            Kind::Value => &self.own == doc,
            Kind::List => doc.as_array().is_some_and(|items| {
                items.len() == self.children.len()
                    && self
                        .children
                        .iter()
                        .all(|(i, n)| n.matches(&items[i.parse::<usize>().unwrap()]))
            }),
            Kind::Object | Kind::Map => doc.as_object().is_some_and(|fields| {
                let own = self.own.as_object().unwrap();
                fields.len() == own.len() + self.children.len()
                    && own.iter().all(|(k, v)| fields.get(k) == Some(v))
                    && self
                        .children
                        .iter()
                        .all(|(k, n)| fields.get(k).is_some_and(|v| n.matches(v)))
            }),
        }
    }
    fn build(
        shape: &dyn DomainShape,
        path: &str,
        mut own: Value,
        old: Option<&Arc<Node>>,
        now: u64,
    ) -> Arc<Self> {
        if let Some(previous) = old.filter(|o| o.matches(&own)) {
            return previous.clone();
        }
        let kind = shape.kind(path).expect("undeclared domain node");
        let old = old.filter(|o| o.kind == kind);
        let mut children = BTreeMap::new();
        let mut add = |k: String, v: Value| {
            let prev = old.and_then(|o| o.children.get(&k));
            children.insert(
                k.clone(),
                Self::build(shape, &child(path, &k), v, prev, now),
            );
        };
        match kind {
            Kind::Value => (),
            Kind::List => {
                for (i, v) in own
                    .take()
                    .as_array_mut()
                    .expect("list")
                    .drain(..)
                    .enumerate()
                {
                    add(i.to_string(), v)
                }
            }
            Kind::Map | Kind::Object => {
                let fields = std::mem::take(own.as_object_mut().expect("object"));
                for (k, v) in fields {
                    if kind == Kind::Map || shape.kind(&child(path, &k)).is_some() {
                        add(k, v)
                    } else {
                        own[k] = v
                    }
                }
            }
        }
        let positions = shape.text_positions(path, &own);
        let mut stamps = BTreeMap::new();
        for ptr in &positions {
            let text = own
                .pointer(ptr)
                .and_then(Value::as_str)
                .expect("declared text");
            let previous = old
                .and_then(|o| Some((o.own.pointer(ptr)?.as_str()?, o.stamps.get(ptr)?)))
                .filter(|(prev, _)| text.starts_with(prev));
            let mut end = 0;
            let versions = segments(text)
                .enumerate()
                .map(|(i, s)| {
                    end += s.len();
                    previous
                        .filter(|(p, _)| end <= p.len())
                        .map_or(now, |(_, versions)| versions[i])
                })
                .collect();
            stamps.insert(ptr.clone(), versions);
        }
        let rev = old
            .filter(|o| {
                o.own == own
                    && o.children.keys().eq(children.keys())
                    && o.stamps.keys().eq(stamps.keys())
            })
            .map_or(now, |o| o.rev);
        let srev = children.values().fold(rev, |r, n| r.max(n.srev));
        let mut h = Sha256::new();
        match kind {
            Kind::Value | Kind::Object => {
                h.update(if kind == Kind::Value { b"v" } else { b"o" });
                h.update(jcs(&normalized(&own, &positions).unwrap()));
            }
            Kind::Map => h.update(b"m"),
            Kind::List => {
                h.update(b"l");
                h.update((children.len() as u64).to_be_bytes());
                for i in 0..children.len() {
                    h.update(children[&i.to_string()].hash)
                }
            }
        }
        if matches!(kind, Kind::Object | Kind::Map) {
            let mut entries: Vec<_> = children.iter().collect();
            entries.sort_by(|(a, _), (b, _)| a.encode_utf16().cmp(b.encode_utf16()));
            for (k, n) in entries {
                h.update(serde_json::to_vec(k).unwrap());
                h.update(n.hash);
            }
        }
        Arc::new(Self {
            rev,
            srev,
            hash: h.finalize().into(),
            kind,
            own,
            children,
            stamps,
        })
    }
    fn project(&self, n: Option<usize>) -> Value {
        let mut own = self.own.clone();
        if let Some(size) = n {
            for ptr in self.stamps.keys() {
                let slot = own.pointer_mut(ptr).unwrap();
                *slot = json!(Window::new(slot.as_str().unwrap(), size));
            }
        }
        own
    }
    pub fn document(&self, n: Option<usize>) -> Value {
        if self.kind == Kind::List {
            return Value::Array(
                (0..self.children.len())
                    .map(|i| self.children[&i.to_string()].document(n))
                    .collect(),
            );
        }
        let mut doc = self.project(n);
        for (k, c) in &self.children {
            doc[k] = c.document(n)
        }
        doc
    }
    pub fn changes_from(&self, old: &Node, n: Option<usize>) -> Vec<Op> {
        let mut prev = old.document(n);
        let next = self.document(n);
        let mut ops = vec![];
        if let Some(size) = n {
            // Handle text positions before diffing the remaining JSON fields.
            self.window_ops("", old, size, &mut prev, &next, &mut ops);
        }
        ops.extend(diff(&prev, &next));
        ops
    }
    fn window_ops(
        &self,
        path: &str,
        old: &Node,
        size: usize,
        prev: &mut Value,
        next: &Value,
        out: &mut Vec<Op>,
    ) {
        for ptr in self.stamps.keys().filter(|p| old.stamps.contains_key(*p)) {
            let p = format!("{path}{ptr}");
            let a = old.own.pointer(ptr).unwrap().as_str().unwrap();
            let b = self.own.pointer(ptr).unwrap().as_str().unwrap();
            if a == b {
                continue;
            }
            let before = prev.pointer_mut(&p).unwrap();
            let after = next.pointer(&p).unwrap();
            if let Some(tail) = b
                .strip_prefix(a)
                .filter(|s| s.len() < size.saturating_add(L))
            {
                out.push(Op::Append {
                    path: child(&p, "text"),
                    tail: Tail::Text(tail.into()),
                });
                out.push(Op::Set {
                    path: child(&p, "length"),
                    value: after["length"].clone(),
                });
                if before["offset"] != after["offset"] {
                    let count =
                        after["offset"].as_u64().unwrap() - before["offset"].as_u64().unwrap();
                    out.push(Op::Trim {
                        path: child(&p, "text"),
                        count: count as usize,
                    });
                    for k in ["offset", "before"] {
                        out.push(Op::Set {
                            path: child(&p, k),
                            value: after[k].clone(),
                        })
                    }
                }
            } else {
                out.push(Op::Set {
                    path: p,
                    value: after.clone(),
                })
            }
            *before = after.clone();
        }
        for (k, v) in &self.children {
            if let Some(o) = old.children.get(k) {
                v.window_ops(&child(path, k), o, size, prev, next, out)
            }
        }
    }
    pub fn snapshot(&self, have: Option<u64>, n: Option<usize>) -> Snapshot {
        let base = have.filter(|&v| v <= self.srev);
        Snapshot {
            base,
            at: self.srev,
            hash: short(&self.hash),
            node: self.partial(base, n),
        }
    }
    fn partial(&self, base: Option<u64>, n: Option<usize>) -> SNode {
        if Some(self.srev) <= base {
            return SNode::Same { same: true };
        }
        let keys = || self.children.keys().cloned().collect();
        let c = self
            .children
            .iter()
            .filter(|(_, v)| Some(v.srev) > base)
            .map(|(k, v)| (k.clone(), v.partial(base, n)))
            .collect();
        match self.kind {
            Kind::Value => SNode::Value { v: self.project(n) },
            Kind::Map => SNode::Map { m: keys(), c },
            Kind::Object => SNode::Object {
                o: self.project(n),
                k: keys(),
                c,
            },
            Kind::List => SNode::List {
                l: self.children.len(),
                c,
            },
        }
    }
}
