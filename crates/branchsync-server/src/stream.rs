use crate::{params::*, wire::*, *};
use axum::{
    extract::RawQuery,
    http::header,
    response::{IntoResponse, Response},
};
use futures::stream;
use std::{convert::Infallible, time::Duration};
use tokio::time::{Instant, sleep_until};

fn checks(tree: &Tree, paths: &[Selection]) -> Vec<Check> {
    paths
        .iter()
        .filter_map(|s| {
            let node = tree.get(&s.path)?;
            Some(Check {
                path: s.path.clone(),
                at: node.srev,
                hash: short(&node.hash),
            })
        })
        .collect()
}
fn frame(tree: &Tree, options: &Options, first: bool, body: Body<'_>) -> (Vec<u8>, bool) {
    let limits = &options.limits;
    let render = |body| {
        let hello = first.then(|| Hello {
            protocol: "branchsync/1",
            schema: tree.shape.id(),
            instance: &tree.instance,
            limits,
        });
        bounded(
            &Event {
                hello,
                rev: tree.rev,
                body,
            },
            limits.max_event,
            true,
        )
    };
    let bytes = match render(body) {
        Ok(event) => return (event, false),
        Err(bytes) => bytes,
    };
    let paths = checks(tree, &options.paths);
    let marker = render(Body::Overflow {
        bytes,
        paths: Some(&paths),
        all: None,
    });
    if paths.len() == options.paths.len()
        && let Ok(marker) = marker
    {
        return (marker, true);
    }
    (
        render(Body::Overflow {
            bytes,
            paths: None,
            all: Some(true),
        })
        .expect("minimal marker checked at subscription"),
        true,
    )
}
fn changes(tree: &Tree, last: Option<&Tree>, paths: &[Selection]) -> Vec<Change> {
    paths
        .iter()
        .filter_map(|s| {
            let path = s.path.clone();
            let current = tree.get(&path);
            let Some(last) = last else {
                return Some(match current {
                    None => read::end(path, "absent"),
                    Some(node) => Change::Snapshot {
                        path,
                        snapshot: s.snapshot(node),
                    },
                });
            };
            match (last.get(&path), current) {
                (Some(_), None) => Some(read::end(path, "deleted")),
                (None, Some(node)) => Some(Change::Snapshot {
                    path,
                    snapshot: node.snapshot(None, s.window),
                }),
                (Some(old), Some(node)) if old.srev != node.srev => {
                    // A watch receiver may skip commits. A snapshot links the last sent
                    // version to the real path version, even if it predates tree.rev.
                    if last.rev + 1 != tree.rev {
                        Some(Change::Snapshot {
                            path,
                            snapshot: node.snapshot(Some(old.srev), s.window),
                        })
                    } else {
                        Some(Change::Delta {
                            path,
                            from: old.srev,
                            ops: node.changes_from(old, s.window),
                        })
                    }
                }
                _ => None,
            }
        })
        .collect()
}

struct Cursor {
    rx: watch::Receiver<Arc<Tree>>,
    options: Options,
    last: Option<Arc<Tree>>,
    deadline: Option<(Instant, Instant)>,
    heartbeat: Instant,
    done: bool,
}
impl Cursor {
    async fn next(&mut self) -> Option<Vec<u8>> {
        let limits = &self.options.limits;
        while !self.done {
            if let Some(last) = &self.last {
                let wake = self
                    .deadline
                    .map_or(self.heartbeat, |(a, b)| a.min(b).min(self.heartbeat));
                tokio::select! {
                    biased;
                    _=sleep_until(wake)=>{
                        if self.deadline.is_some_and(|(a,b)|a.min(b)<=Instant::now()){
                            self.deadline=None;
                            let check=checks(last,&self.options.paths);
                            let (bytes,done)=frame(last,&self.options,false,Body::Check(&check));
                            self.done=done;
                            return Some(bytes)
                        }
                        self.heartbeat=Instant::now()+Duration::from_millis(limits.heartbeat_ms);
                        return Some(b":keepalive\n\n".to_vec())
                    }
                    r=self.rx.changed()=>r.ok()?,
                }
            }
            let tree = self.rx.borrow_and_update().clone();
            let first = self.last.is_none();
            let updates = changes(&tree, self.last.as_deref(), &self.options.paths);
            if !first && updates.is_empty() {
                self.last = Some(tree);
                continue;
            }
            if updates.iter().any(|c| matches!(c, Change::Delta { .. })) {
                let now = Instant::now();
                let limit = self
                    .deadline
                    .map_or(now + Duration::from_millis(limits.check_ms), |(a, _)| a);
                self.deadline = Some((limit, now + Duration::from_millis(limits.quiet_ms)));
            }
            let (bytes, done) = frame(&tree, &self.options, first, Body::Changes(&updates));
            self.done = done;
            if !done {
                self.last = Some(tree)
            }
            return Some(bytes);
        }
        None
    }
}
pub async fn open<D: Domain>(
    State(s): State<Server<D>>,
    RawQuery(q): RawQuery,
) -> Result<Response, Failure> {
    let rx = s.feed.subscribe();
    let tree = rx.borrow().clone();
    let options =
        parse(&tree, q.as_deref().unwrap_or_default(), None).ok_or_else(|| fail(Error::Invalid))?;
    // Reserve room for the worst-case first-frame overflow, including escaped schema ID.
    let limits = &options.limits;
    let hello = Hello {
        protocol: "branchsync/1",
        schema: tree.shape.id(),
        instance: &tree.instance,
        limits,
    };
    let max_marker = Event {
        hello: Some(hello),
        rev: MAX_REV,
        body: Body::Overflow {
            bytes: usize::MAX,
            paths: None,
            all: Some(true),
        },
    };
    if encode(&max_marker).len() + 7 > limits.max_event {
        return Err(fail(Error::Invalid));
    }
    let heartbeat = Instant::now() + Duration::from_millis(limits.heartbeat_ms);
    let cursor = Cursor {
        rx,
        options,
        last: None,
        deadline: None,
        heartbeat,
        done: false,
    };
    let frames = stream::unfold(cursor, |mut c| async move {
        let bytes = c.next().await?;
        Some((Ok::<_, Infallible>(bytes), c))
    });
    Ok((
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        axum::body::Body::from_stream(frames),
    )
        .into_response())
}
