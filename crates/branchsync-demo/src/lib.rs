//! Deterministic Reader domain.
use branchsync_core::*;
use branchsync_server::{Domain, Server};
use serde_json::{Value, json};
use tokio::time::{Duration, sleep};

pub const BOOK: &str = "/books/B";
pub struct ReaderShape(Value);
impl ReaderShape {
    fn spec(&self, path: &str) -> Option<&Value> {
        self.0["nodes"]
            .as_object()?
            .iter()
            .find_map(|(pattern, spec)| {
                let mut parts = path.split('/');
                for token in pattern.split('/') {
                    let actual = parts.next()?;
                    let matches = match token {
                        "{index}" => actual
                            .parse::<usize>()
                            .is_ok_and(|n| n.to_string() == actual),
                        "{book}" => !actual.is_empty(),
                        _ => actual == token,
                    };
                    if !matches {
                        return None;
                    }
                }
                parts.next().is_none().then_some(spec)
            })
    }
}
impl DomainShape for ReaderShape {
    fn id(&self) -> &str {
        self.0["id"].as_str().unwrap()
    }
    fn kind(&self, path: &str) -> Option<Kind> {
        Some(match self.spec(path)?["kind"].as_str()? {
            "object" => Kind::Object,
            "map" => Kind::Map,
            "list" => Kind::List,
            "value" => Kind::Value,
            _ => return None,
        })
    }
    fn text_positions(&self, path: &str, _: &Value) -> Vec<String> {
        self.spec(path)
            .and_then(|s| s["text"].as_array())
            .into_iter()
            .flatten()
            .map(|x| x.as_str().unwrap().into())
            .collect()
    }
}
pub struct Reader {
    chapters: Vec<String>,
    chapter: usize,
    latest: String,
    pending: Option<(usize, String)>,
}
pub fn reader() -> Server<Reader> {
    let mut targets = Targets::default();
    targets.install(BOOK, 1);
    let chapters = vec![
        "晨光穿过松林。🙂 小舟沿河而下，寻找地图上的灯塔。\n".repeat(90),
        "雾散了。远处传来钟声，海鸟在白塔上盘旋。\n".repeat(8),
        "守塔人打开旧日记，里面画着另一条回家的路。\n".into(),
    ];
    Server::new(
        Reader {
            chapters,
            chapter: 0,
            latest: String::new(),
            pending: None,
        },
        targets,
    )
}
impl Reader {
    fn index(&self, w: &Write) -> usize {
        w.args["chapter"].as_u64().map_or_else(
            || self.chapter + usize::from(w.kind == "advance"),
            |n| n as usize,
        )
    }
}
impl Domain for Reader {
    type Shape = ReaderShape;
    fn shape(&self) -> ReaderShape {
        ReaderShape(
            serde_json::from_str(include_str!("../../../examples/reader/shape.json")).unwrap(),
        )
    }
    fn project(&self, targets: &Targets) -> Value {
        let t = targets.get(BOOK).unwrap();
        let interaction=self.pending.as_ref().map(|(chapter,_)|json!({
            "id":t.head.id,"chapter":chapter,"title":"Apply edit?","options":["yes","no"],"actionable":true
        }));
        let chapters = self
            .chapters
            .iter()
            .enumerate()
            .map(|(i, body)| json!({"chapter":i,"body":body}))
            .collect::<Vec<_>>();
        json!({
            "books":{"B":{"title":"The Lighthouse","op":t.head,"ops":t.ops,"chapters":chapters,
                "progress":{"chapter":self.chapter},"requests":interaction.iter().collect::<Vec<_>>() }},
            "views":{"B":{"latest":{"chapter":self.chapter,"text":self.latest},
                "status":{"chapter":self.chapter,"operation":t.head.status,"pending":self.pending.is_some()},
                "interaction":interaction}}
        })
    }
    fn validate(&self, _: &str, w: &Write, tree: &Tree) -> Result<(), Error> {
        if !w.args.is_object()
            || w.args
                .get("chapter")
                .is_some_and(|n| n.as_u64().is_none_or(|n| n >= self.chapters.len() as u64))
            || self.index(w) >= self.chapters.len()
        {
            return Err(Error::Invalid);
        }
        match w.kind.as_str() {
            "read" | "advance" | "summarize" => Ok(()),
            "edit"
                if w.args["text"].is_string()
                    && w.args.get("confirm").is_none_or(Value::is_boolean) =>
            {
                let path = format!("{BOOK}/chapters/{}", self.index(w));
                if w.args
                    .get("expectedHash")
                    .is_some_and(|h| *h != short(&tree.get(&path).unwrap().hash))
                {
                    return Err(Error::Stale);
                }
                Ok(())
            }
            _ => Err(Error::Invalid),
        }
    }
    fn start(&mut self, _: &str, w: &Write) {
        if w.kind == "edit" {
            if w.args["confirm"] == true {
                self.pending = Some((self.index(w), w.args["text"].as_str().unwrap().into()))
            }
        } else {
            self.chapter = self.index(w);
            self.latest.clear();
        }
    }
    async fn run(server: Server<Self>, path: String, w: Write, token: AdmissionToken) {
        if w.args["confirm"] == true && w.kind == "edit" {
            return;
        }
        let current = |t: &Targets| t.token(&path) == Some(&token);
        let output = server.update(|d, t, _| {
            if !current(t) {
                return String::new();
            }
            let i = d.index(&w);
            match w.kind.as_str() {
                "read" => return d.chapters[i].clone(),
                "summarize" => {
                    return format!(
                        "第 {} 章 · 摘要\n{}\n共 {} 个字符。",
                        i + 1,
                        d.chapters[i]
                            .lines()
                            .next()
                            .unwrap_or_default()
                            .chars()
                            .take(80)
                            .collect::<String>(),
                        d.chapters[i].chars().count()
                    );
                }
                "edit" => d.chapters[i] = w.args["text"].as_str().unwrap().into(),
                _ => (),
            }
            t.finish(&token, Status::Completed);
            String::new()
        });
        if !matches!(w.kind.as_str(), "read" | "summarize") {
            return;
        }
        let mut rest = output.as_str();
        let chunk = if w.kind == "read" { 512 } else { 16 };
        loop {
            sleep(Duration::from_millis(30)).await;
            let mut cut = chunk.min(rest.len()); while cut > 0 && !rest.is_char_boundary(cut) { cut -= 1; } let (part, tail) = rest.split_at(cut);
            let more = server.update(|d, t, _| {
                if !current(t) {
                    return false;
                }
                d.latest.push_str(part);
                if tail.is_empty() {
                    t.finish(&token, Status::Completed);
                    false
                } else {
                    true
                }
            });
            if !more {
                break;
            }
            rest = tail;
        }
    }
    fn action(
        &mut self,
        t: &mut Targets,
        path: &str,
        name: &str,
        args: Value,
    ) -> Result<(), Error> {
        let token = t.token(path).ok_or(Error::NotAllowed)?.clone();
        let status = match name {
            "cancel" => Status::Cancelled,
            "answer" if self.pending.is_some() => match args["answer"].as_str() {
                Some("yes") => {
                    let (i, text) = self.pending.take().unwrap();
                    self.chapters[i] = text;
                    Status::Completed
                }
                Some("no") => Status::Cancelled,
                _ => return Err(Error::Invalid),
            },
            _ => return Err(Error::NotAllowed),
        };
        self.pending = None;
        t.finish(&token, status);
        Ok(())
    }
}
