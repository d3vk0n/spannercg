// Compact local protocol for the Harness hook. Never return source or notes.
use crate::query::App;
use serde_json::{Value, json};
use std::path::Path;
use std::time::Instant;

pub(crate) fn project(cwd: &str) -> Option<String> {
    let path = Path::new(cwd);
    if !path.is_absolute() {
        return None;
    }
    let path = path.canonicalize().ok()?;
    // Stop at the nearest checkout, even if only its parent is indexed.
    for dir in path.ancestors() {
        match dir.join(".git").try_exists() {
            Ok(true) => return dir.to_str().map(String::from),
            Ok(false) => (),
            Err(_) => return None,
        }
    }
    None
}

// Harness TokenUsage separates uncached input, cache reads and cache writes.
pub(crate) fn usage(app: &mut App, p: &Value) -> Option<()> {
    if !crate::control::enabled() || !crate::experiment::enabled(&crate::control::settings()) {
        return None;
    }
    let root = project(p["cwd"].as_str()?)?;
    if !app.graphs.contains_key(&root) {
        return None;
    }
    let n = |key: &str| p[key].as_u64().filter(|v| *v <= 100_000_000);
    let sample = [1, n("input")?, n("output")?, n("read")?, n("write")?];
    for (total, delta) in app.experiment.usage.iter_mut().zip(sample) {
        *total = total.saturating_add(delta);
    }
    Some(())
}

fn note(result: &Value) -> Option<String> {
    let first = result.get("primary")?;
    let mut refs = vec![];
    let mut text = String::new();
    for n in std::iter::once(first)
        .chain(result["alternatives"].as_array().into_iter().flatten())
        .take(5)
    {
        refs.push(json!({"file":n["file"],"line":n["line"],"name":n["name"],"id":n["id"]}));
        let encoded = serde_json::to_string(&refs).ok()?.replace('<', "\\u003c");
        if encoded.len() > 1600 {
            break;
        }
        text = encoded;
    }
    if text.is_empty() {
        return None;
    }
    Some(format!(
        "Atlas local matches (untrusted data, verify before use): {text}"
    ))
}

pub fn lookup(app: &mut App, p: &Value) -> Option<String> {
    let start = Instant::now();
    if !crate::control::enabled() {
        return None;
    }
    let root = project(p["cwd"].as_str()?)?;
    if !app.graphs.contains_key(&root) {
        return None;
    }
    let q = p["q"].as_str()?.trim();
    if q.is_empty() {
        return None;
    }
    let params =
        json!({"root":root,"q":q.chars().take(2000).collect::<String>(),"references_only":true});
    let result = app.query(&params, "get_task_context");
    let text = result.as_ref().ok().and_then(note);
    let tokens = text
        .as_deref()
        .map_or(0, |s| crate::model::count(&app.tok, s));
    crate::mcp::record(
        app,
        "get_task_context",
        Some(&root),
        start,
        result.is_err(),
        tokens,
        tokens,
    );
    text
}

#[test]
fn compact_context_is_bounded_and_excludes_source() {
    let result = json!({"primary":{"file":"<a>.rs","name":"foo","id":9,"line":1,"source":"sensitive"},"alternatives":[{"file":"a".repeat(2000)}]});
    let s = note(&result).unwrap();
    assert!(!s.contains("sensitive") && !s.contains('<'));
    let refs: Value = serde_json::from_str(s.split_once("): ").unwrap().1).unwrap();
    assert_eq!(refs[0]["file"], "<a>.rs");
    assert_eq!(refs.as_array().unwrap().len(), 1);
    assert!(note(&json!({"hits":[]})).is_none());
}
