//! HTTP transport for BranchSync v1.
mod params;
mod read;
mod stream;

use axum::{
    Json, Router,
    extract::{Path, Query as Params, State},
    http::StatusCode,
    routing::{get, post},
};
use branchsync_core::*;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::watch;

pub const PREFIX: &str = "/bs/v1";
pub trait Domain: Send + Sized + 'static {
    type Shape: DomainShape;
    fn shape(&self) -> Self::Shape;
    fn project(&self, targets: &Targets) -> Value;
    fn plan(&self, _path: &str, _w: &Write) -> Result<Vec<String>, Error> {
        Ok(vec![])
    }
    fn validate(&self, path: &str, w: &Write, tree: &Tree) -> Result<(), Error>;
    fn start(&mut self, _path: &str, _w: &Write) {}
    fn run(server: Server<Self>, path: String, w: Write) -> impl Future<Output = ()> + Send;
    fn action(
        &mut self,
        targets: &mut Targets,
        path: &str,
        name: &str,
        args: Value,
    ) -> Result<(), Error>;
}
pub struct Server<D> {
    state: Arc<Mutex<(D, Targets)>>,
    feed: watch::Sender<Arc<Tree>>,
}
impl<D> Clone for Server<D> {
    fn clone(&self) -> Self {
        Self {
            state: self.state.clone(),
            feed: self.feed.clone(),
        }
    }
}
impl<D: Domain> Server<D> {
    pub fn new(domain: D, targets: Targets) -> Self {
        let tree = Tree::new(domain.shape(), domain.project(&targets));
        Self {
            state: Arc::new(Mutex::new((domain, targets))),
            feed: watch::channel(Arc::new(tree)).0,
        }
    }
    pub fn current(&self) -> Arc<Tree> {
        self.feed.borrow().clone()
    }
    pub fn update<R>(&self, f: impl FnOnce(&mut D, &mut Targets, &Tree) -> R) -> R {
        let mut state = self.state.lock().unwrap();
        let (domain, targets) = &mut *state;
        let tree = self.current();
        let result = f(domain, targets, &tree);
        if let Some(next) = tree.commit(domain.project(targets)) {
            self.feed.send_replace(Arc::new(next));
        }
        result
    }
    pub fn router(self) -> Router {
        self.at(PREFIX)
    }
    pub fn at(self, prefix: &str) -> Router {
        // Axum catch-alls must be last. Split suffixes from the right in handlers.
        let routes = Router::new()
            .route("/read", get(read::batch::<D>))
            .route("/nodes/{*path}", get(read::single::<D>))
            .route("/stream", get(stream::open::<D>))
            .route("/targets/{*path}", post(submit::<D>).get(resolve::<D>))
            .with_state(self);
        let prefix = prefix.trim_end_matches('/');
        if prefix.is_empty() {
            routes
        } else {
            Router::new().nest(prefix, routes)
        }
    }
}
type Failure = (StatusCode, Json<Value>);
fn fail(err: Error) -> Failure {
    let (status, code) = match err {
        Error::Invalid => (StatusCode::BAD_REQUEST, "invalid"),
        Error::Missing => (StatusCode::NOT_FOUND, "not_found"),
        Error::Stale => (StatusCode::CONFLICT, "stale"),
        Error::NotAllowed => (StatusCode::CONFLICT, "not_allowed"),
    };
    (status, Json(json!({"code":code})))
}
async fn submit<D: Domain>(
    State(s): State<Server<D>>,
    Path(rest): Path<String>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Value>), Failure> {
    let path = format!("/{rest}");
    if let Some(p) = path.strip_suffix("/ops") {
        let w: Write = serde_json::from_value(body).map_err(|_| fail(Error::Invalid))?;
        let fresh = s
            .update(|d, t, tree| {
                t.admit(
                    p,
                    &w,
                    tree.rev + 1,
                    || d.plan(p, &w),
                    || d.validate(p, &w, tree),
                )
                .inspect(|&fresh| {
                    if fresh {
                        d.start(p, &w)
                    }
                })
            })
            .map_err(fail)?;
        let response = json!({"op":w.id});
        if fresh {
            tokio::spawn(D::run(s, p.into(), w));
        }
        Ok((StatusCode::ACCEPTED, Json(response)))
    } else if let Some((p, name)) = path.rsplit_once("/actions/") {
        s.update(|d, t, _| {
            let head = &t.get(p).ok_or(Error::Missing)?.head;
            if body["expect"] != head.id {
                return Err(Error::Stale);
            }
            if head.status != Status::Running {
                return Err(Error::NotAllowed);
            }
            d.action(t, p, name, body)
        })
        .map_err(fail)?;
        Ok((StatusCode::OK, Json(json!({"ok":true}))))
    } else {
        Err(fail(Error::Missing))
    }
}
async fn resolve<D: Domain>(
    State(s): State<Server<D>>,
    Path(rest): Path<String>,
    Params(q): Params<Query>,
) -> Result<Json<Value>, Failure> {
    let (p, id) = rest
        .rsplit_once("/ops/")
        .ok_or_else(|| fail(Error::Missing))?;
    if !valid_id(id) || !valid_id(&q.expect) || q.at > MAX_REV {
        return Err(fail(Error::Invalid));
    }
    let state = s.state.lock().unwrap();
    Ok(Json(json!(outcome(
        &s.current().instance,
        state.1.get(&format!("/{p}")),
        id,
        &q
    ))))
}
