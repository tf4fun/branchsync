use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const L: usize = 4096;
pub type Hash = [u8; 32];
pub fn short(h: &Hash) -> String {
    B64.encode(&h[..16])
}
pub fn random_id() -> String {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).expect("OS entropy");
    B64.encode(bytes)
}
pub fn valid_id(id: &str) -> bool {
    id.len() == 22 && B64.decode(id).is_ok()
}

pub fn jcs(v: &Value) -> String {
    match v {
        Value::Object(m) => {
            let mut keys: Vec<_> = m.keys().collect();
            keys.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
            let parts = keys
                .into_iter()
                .map(|k| format!("{}:{}", serde_json::to_string(k).unwrap(), jcs(&m[k])))
                .collect::<Vec<_>>();
            format!("{{{}}}", parts.join(","))
        }
        Value::Array(a) => format!("[{}]", a.iter().map(jcs).collect::<Vec<_>>().join(",")),
        Value::Number(n) => ryu_js::Buffer::new()
            .format_finite(n.as_f64().unwrap())
            .to_owned(),
        _ => v.to_string(),
    }
}

pub fn segments(mut text: &str) -> impl Iterator<Item = &str> {
    std::iter::from_fn(move || {
        if text.is_empty() {
            return None;
        }
        let (part, rest) = text.split_at(text.floor_char_boundary(L));
        text = rest;
        Some(part)
    })
}
pub fn chain(before: Hash, part: &str) -> Hash {
    Sha256::new()
        .chain_update(before)
        .chain_update(part)
        .finalize()
        .into()
}
pub fn text_hash(length: usize, before: Hash, text: &str) -> Hash {
    let last = segments(text).fold(before, chain);
    Sha256::new()
        .chain_update(b"t")
        .chain_update((length as u64).to_be_bytes())
        .chain_update(last)
        .finalize()
        .into()
}

#[derive(Serialize, Deserialize, Debug)]
pub struct Window {
    pub before: String,
    pub length: usize,
    pub offset: usize,
    pub text: String,
}
impl Window {
    pub fn new(text: &str, n: usize) -> Self {
        assert!(n > 0);
        let mut offset = 0;
        let mut state = [0; 32];
        for part in segments(text) {
            if text.len() - offset - part.len() < n {
                break;
            }
            state = chain(state, part);
            offset += part.len();
        }
        Self {
            before: B64.encode(state),
            length: text.len(),
            offset,
            text: text[offset..].into(),
        }
    }
    pub fn hash(&self) -> Option<Hash> {
        let before: Hash = B64.decode(&self.before).ok()?.try_into().ok()?;
        if self.offset.checked_add(self.text.len())? != self.length
            || (self.offset == 0 && before != [0; 32])
        {
            return None;
        }
        Some(text_hash(self.length, before, &self.text))
    }
}

/// Replace only declared positions, never arbitrary fields named "text".
pub fn normalized(value: &Value, positions: &[String]) -> Option<Value> {
    let mut out = value.clone();
    for ptr in positions {
        let slot = out.pointer_mut(ptr)?;
        let hash = if let Some(s) = slot.as_str() {
            text_hash(s.len(), [0; 32], s)
        } else {
            serde_json::from_value::<Window>(slot.clone())
                .ok()?
                .hash()?
        };
        *slot = Value::String(format!("#{}", B64.encode(hash)));
    }
    Some(out)
}
