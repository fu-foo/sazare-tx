use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Build a deterministic cache key from method/path/query/body.
///
/// JSON bodies are reparsed and re-serialized in a canonical form (object
/// keys sorted) so that semantically-equivalent requests with different
/// whitespace or key ordering hit the same cache entry.
///
/// Query strings are sorted alphabetically by key.
pub fn cache_key(method: &str, path: &str, query: Option<&str>, body: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(method.to_uppercase().as_bytes());
    hasher.update(b"\n");
    hasher.update(path.as_bytes());
    hasher.update(b"\n");

    if let Some(q) = query {
        let mut params: Vec<(&str, &str)> = q
            .split('&')
            .filter_map(|p| {
                let mut it = p.splitn(2, '=');
                Some((it.next()?, it.next().unwrap_or("")))
            })
            .collect();
        params.sort();
        for (k, v) in params {
            hasher.update(k.as_bytes());
            hasher.update(b"=");
            hasher.update(v.as_bytes());
            hasher.update(b"&");
        }
    }
    hasher.update(b"\n");

    if !body.is_empty() {
        match serde_json::from_slice::<Value>(body) {
            Ok(v) => {
                let canon = canonicalize_json(&v);
                hasher.update(canon.as_bytes());
            }
            Err(_) => hasher.update(body),
        }
    }

    hex::encode(hasher.finalize())
}

fn canonicalize_json(v: &Value) -> String {
    let mut out = String::new();
    write_canonical(v, &mut out);
    out
}

fn write_canonical(v: &Value, out: &mut String) {
    match v {
        Value::Object(map) => {
            let sorted: BTreeMap<&str, &Value> = map.iter().map(|(k, v)| (k.as_str(), v)).collect();
            out.push('{');
            let mut first = true;
            for (k, v) in sorted {
                if !first {
                    out.push(',');
                }
                first = false;
                out.push('"');
                out.push_str(k);
                out.push_str("\":");
                write_canonical(v, out);
            }
            out.push('}');
        }
        Value::Array(arr) => {
            out.push('[');
            for (i, item) in arr.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::String(s) => {
            out.push_str(&serde_json::to_string(s).unwrap_or_default());
        }
        other => {
            out.push_str(&other.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_stable_across_key_order() {
        let body_a = br#"{"a": 1, "b": 2}"#;
        let body_b = br#"{"b": 2, "a": 1}"#;
        assert_eq!(
            cache_key("POST", "/foo", None, body_a),
            cache_key("POST", "/foo", None, body_b)
        );
    }

    #[test]
    fn key_stable_across_query_order() {
        let a = cache_key("GET", "/foo", Some("x=1&y=2"), &[]);
        let b = cache_key("GET", "/foo", Some("y=2&x=1"), &[]);
        assert_eq!(a, b);
    }

    #[test]
    fn key_changes_with_path() {
        let a = cache_key("GET", "/foo", None, &[]);
        let b = cache_key("GET", "/bar", None, &[]);
        assert_ne!(a, b);
    }
}
