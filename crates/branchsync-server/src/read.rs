use crate::{params::*, wire::*, *};
use axum::{
    extract::RawQuery,
    http::header,
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct Read<'a> {
    instance: &'a str,
    rev: u64,
    #[serde(flatten)]
    body: ResultBody,
}
#[derive(Serialize)]
#[serde(untagged)]
enum ResultBody {
    Batch {
        results: Vec<Item>,
    },
    Single {
        change: Change,
    },
    Same {
        at: u64,
        hash: String,
        unchanged: bool,
    },
}
#[derive(Serialize)]
#[serde(untagged)]
enum Item {
    Change(Change),
    Same {
        path: String,
        at: u64,
        hash: String,
        unchanged: bool,
    },
}

pub fn end(path: String, reason: &'static str) -> Change {
    Change::End {
        path,
        end: End {
            reason,
            r#final: false,
        },
    }
}
fn read(
    tree: &Tree,
    raw: Option<String>,
    single: Option<&str>,
    policy: ReadPolicy,
) -> Result<Response, Failure> {
    let options = parse(
        tree,
        raw.as_deref().unwrap_or_default(),
        single,
        policy.min_window,
        policy.require_instance,
    )
    .ok_or_else(|| fail(Error::Invalid))?;
    let mut results: Vec<_> = options
        .paths
        .into_iter()
        .map(|s| {
            let path = s.path.clone();
            let Some(node) = tree.get(&path) else {
                return Item::Change(end(path, "absent"));
            };
            let hash = short(&node.hash);
            if s.hash.as_ref() == Some(&hash) {
                Item::Same {
                    path,
                    at: node.srev,
                    hash,
                    unchanged: true,
                }
            } else {
                Item::Change(Change::Snapshot {
                    path,
                    snapshot: s.snapshot(node),
                })
            }
        })
        .collect();
    let body = if single.is_some() {
        match results.pop().unwrap() {
            Item::Change(change) => ResultBody::Single { change },
            Item::Same {
                at,
                hash,
                unchanged,
                ..
            } => ResultBody::Same {
                at,
                hash,
                unchanged,
            },
        }
    } else {
        ResultBody::Batch { results }
    };
    let Ok(bytes) = bounded(
        &Read {
            instance: &tree.instance,
            rev: tree.rev,
            body,
        },
        options.max_response,
        false,
    ) else {
        return Ok(StatusCode::PAYLOAD_TOO_LARGE.into_response());
    };
    Ok(([(header::CONTENT_TYPE, "application/json")], bytes).into_response())
}
pub async fn batch<D: Domain>(
    State(s): State<Server<D>>,
    RawQuery(q): RawQuery,
) -> Result<Response, Failure> {
    read(&s.current(), q, None, s.read_policy)
}
#[derive(Deserialize)]
struct SegmentQuery {
    instance: Option<String>,
    at: u64,
}
pub async fn single<D: Domain>(
    State(s): State<Server<D>>,
    Path(rest): Path<String>,
    uri: axum::http::Uri,
) -> Result<Response, Failure> {
    let tree = s.current();
    let path = format!("/{rest}");
    if let Some((text, i)) = path.rsplit_once("/segments/")
        && !i.contains('/')
    {
        if !s.read_policy.segments {
            return Err(fail(Error::Missing));
        }
        let bad = || fail(Error::Invalid);
        let i = i.parse().map_err(|_| bad())?;
        let Params(args) = Params::<SegmentQuery>::try_from_uri(&uri).map_err(|_| bad())?;
        let instance = match args.instance.as_deref() {
            Some(i) => i,
            None if !s.read_policy.require_instance => &tree.instance,
            None => return Err(bad()),
        };
        let segment = tree.segment(text, i, instance, args.at).map_err(|e| {
            fail(match e {
                SegmentError::Stale => Error::Stale,
                SegmentError::Future => Error::Invalid,
                SegmentError::NotFound => Error::Missing,
            })
        })?;
        return Ok(Json(segment).into_response());
    }
    if !s.read_policy.nodes {
        return Err(fail(Error::Missing));
    }
    read(
        &tree,
        uri.query().map(str::to_owned),
        Some(&path),
        s.read_policy,
    )
}
