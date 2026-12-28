use serde_json::{Value, json};
#[derive(PartialEq, Debug, Clone, Copy)]
enum Intent {
    Locate,
    Callers,
    Explain,
    Fix,
    Refactor,
    General,
}
fn intent(q: &str) -> Intent {
    let q = q.to_lowercase();
    let has = |prefixes: &[&str]| {
        q.split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|w| prefixes.iter().any(|p| w.starts_with(p)))
    };
    if has(&[
        "refactor",
        "rewrite",
        "redesign",
        "рефактор",
        "перепиш",
        "переработ",
    ]) {
        Intent::Refactor
    } else if has(&["fix", "debug", "bug", "error", "исправ", "ошиб", "почин"]) {
        Intent::Fix
    } else if has(&["caller", "вызыва", "использует", "uses"]) || q.contains("who calls")
    {
        Intent::Callers
    } else if has(&["explain", "how", "объясн", "работает", "поясн"]) {
        Intent::Explain
    } else if has(&["where", "locate", "где", "найди"]) {
        Intent::Locate
    } else {
        Intent::General
    }
}

pub(crate) fn needs_graph(q: &str) -> bool {
    matches!(intent(q), Intent::Fix | Intent::Refactor)
}

pub struct Plan {
    pub budget: usize,
    pub args: Value,
    compact: bool,
    adaptive: bool,
    intent: Intent,
}
impl Plan {
    pub fn new(tool: &str, a: &Value, settings: &Value) -> Self {
        let mode = a["format"]
            .as_str()
            .unwrap_or(match settings["profile"].as_str() {
                Some("economy") => "compact",
                Some("quality") => "full",
                _ => "balanced",
            });
        let compact = mode == "compact";
        let full = mode == "full";
        let adaptive = !full
            && tool == "get_task_context"
            && a["references_only"] != true
            && a["force_source"] != true;
        let intent = if tool == "get_task_context" && a["explore"] == true {
            Intent::General
        } else {
            intent(a["q"].as_str().unwrap_or(""))
        };
        let mut args = a.clone();
        let (cap, alternatives, depth) = if compact {
            (1000, 2, 1)
        } else if full {
            (6000, 10, 4)
        } else {
            (2500, 5, 2)
        };
        let target = if adaptive {
            match intent {
                Intent::Locate => 100,
                Intent::Callers => 250,
                Intent::Explain => 800,
                Intent::Fix => 1500,
                Intent::Refactor => 3000,
                Intent::General => cap,
            }
        } else {
            cap
        };
        let budget = a["token_budget"]
            .as_u64()
            .unwrap_or_else(|| {
                settings["budget"]
                    .as_u64()
                    .unwrap_or(cap)
                    .min(cap)
                    .min(target)
            })
            .clamp(64, 32000) as usize;
        if tool == "get_task_context" && args.is_object() {
            args["_alternatives"] = json!(alternatives);
            if args["depth"].is_null() {
                args["depth"] = json!(depth);
            }
            if adaptive && intent == Intent::Callers {
                args["mode"] = json!("impact");
            }
            if adaptive && intent == Intent::Locate {
                args["references_only"] = json!(true);
            }
        }
        Self {
            budget,
            args,
            compact,
            adaptive,
            intent,
        }
    }
    pub fn transforms(&self, tool: &str) -> bool {
        self.adaptive
            || (self.compact
                && matches!(
                    tool,
                    "search_code"
                        | "semantic_search"
                        | "get_impact"
                        | "find_tests"
                        | "trace_flow"
                        | "get_symbol"
                ))
    }
    pub fn render(&self, tool: &str, mut v: Value) -> Value {
        if self.compact
            && matches!(tool, "search_code" | "semantic_search")
            && let Some(items) = v.as_array()
        {
            let mut groups = std::collections::BTreeMap::<String, Vec<Value>>::new();
            for (i, n) in items.iter().enumerate() {
                groups
                    .entry(n["file"].as_str().unwrap_or("").into())
                    .or_default()
                    .push(json!([i + 1, n["id"], n["line"], n["name"]]));
            }
            let mut rows: Vec<_> = groups
                .into_iter()
                .map(|(file, hits)| json!({"file":file,"hits":hits}))
                .collect();
            rows.sort_by_key(|r| r["hits"][0][0].as_u64());
            return json!(rows);
        }
        let session = self.args["session_id"].is_string();
        if self.adaptive
            || (self.compact
                && matches!(
                    tool,
                    "get_impact" | "find_tests" | "trace_flow" | "get_symbol"
                ))
        {
            if self.adaptive
                && self.intent == Intent::Callers
                && let Some(obj) = v.as_object_mut()
            {
                for k in ["source", "alternatives", "api_links", "architecture"] {
                    obj.remove(k);
                }
            }
            if let Some(obj) = v.as_object_mut() {
                obj.retain(|_, val| {
                    !val.is_null()
                        && val.as_str() != Some("")
                        && !val.as_array().is_some_and(Vec::is_empty)
                });
            }
            for key in ["primary", "symbol"] {
                if let Some(n) = v.get_mut(key) {
                    trim(n, session);
                }
            }
            for key in ["dependencies", "alternatives", "links"] {
                if let Some(list) = v.get_mut(key).and_then(Value::as_array_mut) {
                    for item in list {
                        if key == "alternatives" {
                            trim(item, false)
                        } else if let Some(n) = item.get_mut("node") {
                            trim(n, session)
                        }
                    }
                }
            }
        }
        v
    }
}
fn trim(n: &mut Value, session: bool) {
    if let Some(obj) = n.as_object_mut() {
        obj.retain(|k, _value| {
            matches!(k.as_str(), "id" | "file" | "line" | "name")
                || (session && (k == "end" || (k == "test" && _value == true)))
        });
    }
}
#[test]
fn plans() {
    for (q, n) in [
        ("где находится login", 100),
        ("who calls login", 250),
        ("объясни login", 800),
        ("fix login", 1500),
        ("перепиши login", 2500),
    ] {
        let p = Plan::new("get_task_context", &json!({"q":q}), &json!({}));
        assert_eq!(p.budget, n);
    }
    let p = Plan::new(
        "get_task_context",
        &json!({"q":"где","token_budget":4200,"format":"full"}),
        &json!({}),
    );
    assert_eq!(p.budget, 4200);
    assert_ne!(p.args["references_only"], true);
}
