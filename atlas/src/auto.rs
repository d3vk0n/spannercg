// Only route unambiguous graph requests. Never discard arbitrary task details.
use crate::query::App;
use serde_json::{Value, json};

fn graph_request(q: &str) -> Option<(&str, &'static [&'static str])> {
    let q = q.trim().trim_end_matches('?');
    let (prefix, name) = q.rsplit_once(char::is_whitespace)?;
    let steps: &'static [&'static str] = match prefix.trim().to_lowercase().as_str() {
        "who calls" | "callers of" | "кто вызывает" => &["callers"],
        "callees of" | "что вызывает" | "зависимости функции" => {
            &["callees"]
        }
        "tests for" | "тесты для" => &["tests"],
        "tests for callees of" | "тесты зависимостей функции" => {
            &["callees", "tests"]
        }
        "callees of callers of" | "зависимости вызывающих функций для" => {
            &["callers", "callees"]
        }
        _ => return None,
    };
    Some((name.trim_matches('`'), steps))
}

pub(crate) fn select(app: &App, a: &Value) -> (&'static str, Value, bool) {
    let plain = || ("mcp", a.clone(), false);
    if [
        "explore",
        "references_only",
        "force_source",
        "known_revision",
        "reset_session",
        "format",
        "depth",
        "mode",
    ]
    .iter()
    .any(|k| a.get(*k).is_some())
    {
        return ("manual", a.clone(), false);
    }
    let q = a["q"].as_str().unwrap_or("").trim();
    if let Some((name, steps)) = graph_request(q) {
        if a.get("session_id").is_some() {
            return plain();
        }
        let ids = app
            .graphs
            .get(a["root"].as_str().unwrap_or(""))
            .and_then(|g| g.names.get(name));
        let Some(ids) = ids.filter(|ids| ids.len() == 1) else {
            return ("mcp", a.clone(), true);
        };
        let id = *ids.iter().next().unwrap();
        if a.get("id").is_some() && a["id"] != id {
            return ("mcp", a.clone(), true);
        }
        let mut args = json!({"root":a["root"],"id":id,"steps":steps});
        if let Some(b) = a.get("token_budget") {
            args["token_budget"] = b.clone()
        }
        return ("code", args, false);
    }
    if crate::economy::needs_graph(q) {
        let mut args = a.clone();
        args["explore"] = json!(true);
        args["depth"] = json!(1);
        if a["id"].is_u64() {
            args.as_object_mut().unwrap().remove("q");
        }
        return ("explore", args, false);
    }
    plain()
}

#[test]
fn precise_requests() {
    assert_eq!(
        graph_request("Кто вызывает `fit`?"),
        Some(("fit", &["callers"][..]))
    );
    assert_eq!(
        graph_request("tests for callees of bounded").unwrap().1,
        ["callees", "tests"]
    );
    assert!(graph_request("who calls fit and why").is_none());
    assert!(crate::economy::needs_graph("исправь обработку очереди"));
    assert!(!crate::economy::needs_graph("where is fit"));
}
