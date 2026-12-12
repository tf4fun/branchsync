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
struct Cursor<D: Domain> {
    server: Server<D>,
    rx: watch::Receiver<Arc<Tree>>,
    options: Options,
    subscriber: Subscriber,
    heartbeat: Instant,
}
impl<D: Domain> Drop for Cursor<D> {
    fn drop(&mut self) {
        self.server.follow(&self.options.paths, false);
    }
}
impl<D: Domain> Cursor<D> {
    async fn next(&mut self) -> Option<(Vec<u8>, bool)> {
        loop {
            if let Some(event) = self.subscriber.pop() {
                return Some(frame(
                    self.subscriber.tree(),
                    &self.options,
                    event.first,
                    event.update.body(),
                ));
            }
            let wake = self
                .subscriber
                .deadline()
                .map(Instant::from_std)
                .map_or(self.heartbeat, |d| d.min(self.heartbeat));
            tokio::select! {
                biased;
                _ = sleep_until(wake) => {
                    let now = Instant::now();
                    self.subscriber.checkpoints(now.into_std());
                    if now >= self.heartbeat {
                        self.heartbeat = now + Duration::from_millis(self.options.limits.heartbeat_ms);
                        return Some((b":keepalive\n\n".to_vec(), false));
                    }
                }
                result = self.rx.changed() => {
                    result.ok()?;
                    let tree = self.rx.borrow_and_update().clone();
                    self.subscriber.publish(tree, Instant::now().into_std());
                }
            }
        }
    }
}
pub async fn open<D: Domain>(
    State(s): State<Server<D>>,
    RawQuery(q): RawQuery,
) -> Result<Response, Failure> {
    let policy = s.stream_policy;
    let tree = s.current();
    let options = parse(
        &tree,
        q.as_deref().unwrap_or_default(),
        None,
        policy.min_window,
        policy.require_instance,
    )
    .ok_or_else(|| fail(Error::Invalid))?;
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
    let pacer = Pacer::new(
        Duration::from_millis(limits.check_ms),
        Duration::from_millis(limits.quiet_ms),
    );
    s.follow(&options.paths, true);
    let mut rx = s.feed.subscribe();
    let tree = rx.borrow_and_update().clone();
    let subscriber = Subscriber::new(tree, options.paths.clone(), pacer, policy.queue_budget);
    let cursor = Cursor {
        server: s,
        rx,
        options,
        subscriber,
        heartbeat,
    };
    let frames = stream::unfold(Some(cursor), |cursor| async move {
        let mut c = cursor?;
        let (bytes, done) = c.next().await?;
        Some((Ok::<_, Infallible>(bytes), (!done).then_some(c)))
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
