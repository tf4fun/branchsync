use branchsync_core::{wire::Limits, *};
use std::collections::HashSet;

#[derive(Clone, Copy)]
pub struct StreamPolicy {
    pub min_window: usize,
    /// Require an instance when resuming from `have`.
    pub require_instance: bool,
    pub queue_budget: usize,
}
impl Default for StreamPolicy {
    fn default() -> Self {
        Self {
            min_window: 1,
            require_instance: true,
            queue_budget: 1 << 20,
        }
    }
}
#[derive(Clone, Copy)]
pub struct ReadPolicy {
    pub min_window: usize,
    /// Require an instance for `have` and segment reads.
    pub require_instance: bool,
    pub segments: bool,
    pub nodes: bool,
}
impl Default for ReadPolicy {
    fn default() -> Self {
        Self {
            min_window: 1,
            require_instance: true,
            segments: true,
            nodes: true,
        }
    }
}
pub struct Options {
    pub paths: Vec<Selection>,
    pub limits: Limits,
    pub max_response: usize,
}
pub fn parse(
    tree: &Tree,
    query: &str,
    single: Option<&str>,
    min_window: usize,
    require_instance: bool,
) -> Option<Options> {
    let mut limits = Limits {
        max_event: 1 << 20,
        segment_bytes: L,
        check_ms: 2000,
        quiet_ms: 500,
        heartbeat_ms: 15000,
        outcome_depth: K,
        profile: "strict".into(),
    };
    let mut max_response = usize::MAX;
    let pairs = url::form_urlencoded::parse(query.as_bytes()).collect::<Vec<_>>();
    let mut paths: Vec<Selection> = vec![];
    let mut instance = None;
    let mut seen = HashSet::new();
    let mut add = |path: &str| -> Option<()> {
        tokens(path)?;
        if tree.shape.kind(path).is_none() || paths.iter().any(|s| overlap(&s.path, path)) {
            return None;
        }
        paths.push(Selection {
            path: path.into(),
            ..Default::default()
        });
        Some(())
    };
    if let Some(p) = single {
        add(p)?
    }
    for (k, v) in &pairs {
        if k == "follow" && single.is_none() {
            add(v)?
        }
    }
    if paths.is_empty() {
        return None;
    }
    for (k, v) in &pairs {
        let num = || v.parse::<u64>().ok().filter(|n| (1..=MAX_REV).contains(n));
        if !matches!(k.as_ref(), "follow" | "window" | "have" | "hash") && !seen.insert(k) {
            return None;
        }
        match k.as_ref() {
            "follow" if single.is_none() => (),
            "instance" => instance = Some(v.as_ref()),
            "profile" if matches!(v.as_ref(), "strict" | "stream" | "version") => {
                limits.profile = v.to_string()
            }
            "maxEvent" => limits.max_event = usize::try_from(num()?).ok()?,
            "maxResponse" => max_response = usize::try_from(num()?).ok()?,
            "checkMs" => limits.check_ms = num()?,
            "quietMs" => limits.quiet_ms = num()?,
            "window" | "have" | "hash" => {
                let (p, x) = if let Some(p) = single {
                    (p, v.as_ref())
                } else {
                    v.rsplit_once(':')?
                };
                let s = paths.iter_mut().find(|s| s.path == p)?;
                match k.as_ref() {
                    "window" if s.window.is_none() => {
                        s.window = Some(
                            x.parse()
                                .ok()
                                .filter(|n| (min_window.max(1)..=1 << 24).contains(n))?,
                        )
                    }
                    "have" if s.have.is_none() => {
                        s.have = Some(x.parse().ok().filter(|n| *n <= MAX_REV)?)
                    }
                    "hash" if s.hash.is_none() && valid_id(x) => s.hash = Some(x.into()),
                    _ => return None,
                }
            }
            _ => return None,
        }
    }
    if limits.max_event < 512 {
        return None;
    }
    for s in &mut paths {
        if require_instance && s.have.is_some() && instance.is_none() {
            return None;
        }
        if instance.is_some_and(|i| i != tree.instance) {
            s.have = None;
            s.hash = None
        }
    }
    Some(Options {
        paths,
        limits,
        max_response,
    })
}
fn overlap(a: &str, b: &str) -> bool {
    let (a, b) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    b.strip_prefix(a)
        .is_some_and(|r| r.is_empty() || r.starts_with('/'))
}
