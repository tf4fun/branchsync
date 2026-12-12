use crate::{random_id, valid_id};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const K: usize = 64;
#[derive(Deserialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Write {
    pub id: String,
    pub expect: String,
    pub kind: String,
    pub args: Value,
}
#[derive(Serialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Running,
    Completed,
    Failed,
    Cancelled,
}
#[derive(Serialize, Clone, Debug)]
pub struct Head {
    pub id: String,
    pub after: Option<String>,
    pub kind: String,
    pub status: Status,
}
#[derive(Serialize, Clone, Debug)]
pub struct Record {
    #[serde(flatten)]
    pub head: Head,
    pub rev: u64,
}
pub struct Target {
    pub held_since: u64,
    pub head: Head,
    pub ops: VecDeque<Record>,
}
#[derive(Default)]
pub struct Targets(BTreeMap<String, Target>);
#[derive(PartialEq, Debug)]
pub enum Error {
    Invalid,
    Stale,
    NotAllowed,
    Missing,
}

#[derive(Serialize, Debug)]
#[serde(tag = "outcome", rename_all = "lowercase")]
pub enum Outcome<'a> {
    Admitted { record: &'a Record },
    Open,
    Superseded,
    Unknown { reason: &'static str },
}
#[derive(Deserialize)]
pub struct Query {
    pub instance: String,
    pub expect: String,
    pub at: u64,
}
/// `at` is the observed srev of W **or W/op**, not a CAS on the latest tree.
pub fn outcome<'a>(instance: &str, target: Option<&'a Target>, id: &str, q: &Query) -> Outcome<'a> {
    use Outcome::*;
    if q.instance != instance {
        return Unknown {
            reason: "restarted",
        };
    }
    let Some(t) = target.filter(|t| t.held_since <= q.at) else {
        return Unknown { reason: "released" };
    };
    if let Some(record) = t.ops.iter().find(|r| r.head.id == id) {
        return Admitted { record };
    }
    if t.head.id == q.expect {
        return Open;
    }
    if t.ops
        .iter()
        .any(|r| r.head.after.as_ref() == Some(&q.expect))
    {
        return Superseded;
    }
    Unknown { reason: "expired" }
}
impl Targets {
    pub fn install(&mut self, path: &str, rev: u64) {
        self.0.insert(
            path.into(),
            Target {
                held_since: rev,
                head: Head {
                    id: random_id(),
                    after: None,
                    kind: "init".into(),
                    status: Status::Completed,
                },
                ops: VecDeque::new(),
            },
        );
    }
    pub fn release(&mut self, path: &str) {
        self.0.remove(path);
    }
    pub fn get(&self, path: &str) -> Option<&Target> {
        self.0.get(path)
    }
    /// The caller holds its projection lock throughout planning, validation and publication.
    /// Returns false for a repeat: do not schedule another worker.
    pub fn admit(
        &mut self,
        path: &str,
        w: &Write,
        rev: u64,
        plan: impl FnOnce() -> Result<Vec<String>, Error>,
        validate: impl FnOnce() -> Result<(), Error>,
    ) -> Result<bool, Error> {
        if !valid_id(&w.id) || !valid_id(&w.expect) || w.kind.is_empty() {
            return Err(Error::Invalid);
        }
        let primary = self.get(path).ok_or(Error::Missing)?;
        if primary.head.id == w.id {
            return Ok(false);
        }
        if primary.head.id != w.expect {
            return Err(Error::Stale);
        }
        if primary.head.status == Status::Running {
            return Err(Error::NotAllowed);
        }
        let mut paths: BTreeSet<_> = plan()?.into_iter().collect();
        paths.insert(path.to_owned());
        for p in &paths {
            let t = self.get(p).ok_or(Error::Missing)?;
            if t.head.status == Status::Running
                || t.head.id == w.id
                || t.ops
                    .iter()
                    .any(|r| r.head.id == w.id || r.head.after.as_ref() == Some(&w.id))
            {
                return Err(Error::NotAllowed);
            }
        }
        validate()?;
        for p in paths {
            let t = self.0.get_mut(&p).unwrap();
            t.head = Head {
                id: w.id.clone(),
                after: Some(t.head.id.clone()),
                kind: w.kind.clone(),
                status: Status::Running,
            };
            if t.ops.len() == K {
                t.ops.pop_front();
            }
            t.ops.push_back(Record {
                head: t.head.clone(),
                rev,
            });
        }
        Ok(true)
    }
    pub fn finish(&mut self, id: &str, status: Status) {
        for t in self
            .0
            .values_mut()
            .filter(|t| t.head.id == id && t.head.status == Status::Running)
        {
            t.head.status = status;
            t.ops.back_mut().unwrap().head.status = status;
        }
    }
}
