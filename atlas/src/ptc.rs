// A closed graph language. Never forward user-supplied tool names or arguments.
use crate::{model::count, query::App};
use serde_json::{Value, json};
use std::collections::BTreeSet;

#[derive(Default)]
pub(crate) struct Measure {
    pub calls: u64,
    pub tokens: u64,
    pub limited: bool,
}

fn operations(a: &Value) -> Result<Vec<&'static str>, String> {
    let steps = a["steps"]
        .as_array()
        .filter(|s| (1..=4).contains(&s.len()))
        .ok_or("Expected 1–4 graph steps")?;
    steps
        .iter()
        .map(|op| match op.as_str() {
            Some("callers") => Ok("get_impact"),
            Some("callees") => Ok("trace_flow"),
            Some("tests") => Ok("find_tests"),
            _ => Err("Unknown graph operation".into()),
        })
        .collect()
}

pub(crate) fn run(
    app: &mut App,
    a: &Value,
    budget: usize,
    m: &mut Measure,
) -> Result<Value, String> {
    let steps = operations(a)?;
    let root = a["root"].as_str().ok_or("Select root")?;
    let graph = app.graphs.get(root).ok_or("Unknown project")?;
    let mut search = None;
    let seed = match (a.get("id"), a.get("q")) {
        (Some(id), None) => id
            .as_u64()
            .filter(|id| graph.nodes.contains_key(id))
            .ok_or("Unknown symbol")?,
        (None, Some(q)) => {
            let name = q
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 256)
                .ok_or("Expected exact symbol name")?;
            let ids = graph
                .names
                .get(name)
                .filter(|ids| ids.len() == 1)
                .ok_or("Missing or ambiguous symbol. Use search_code and pass id.")?;
            search = Some(name);
            *ids.iter().next().unwrap()
        }
        _ => return Err("Specify either id or exact q".into()),
    };
    let start = std::time::Instant::now();
    let mut query = |tool: &str, args: Value| -> Result<Value, String> {
        if m.calls >= 16 || start.elapsed().as_millis() >= 500 {
            return Err("Graph plan exceeded limits. Narrow the query.".into());
        }
        let result = app.query(&args, tool)?;
        m.calls += 1;
        let tokens = count(&app.tok, &result.to_string());
        m.tokens += tokens as u64;
        m.limited |= tokens > budget;
        if start.elapsed().as_millis() >= 500 {
            return Err("Graph plan exceeded time limit".into());
        }
        Ok(result)
    };
    if let Some(q) = search {
        let hits = query("search_code", json!({"root":root,"q":q}))?;
        if !hits
            .as_array()
            .is_some_and(|hits| hits.iter().any(|h| h["id"] == seed))
        {
            return Err("Exact hit outside search window. Pass id.".into());
        }
    }
    let mut frontier = BTreeSet::from([seed]);
    let mut rows = vec![];
    let mut truncated = false;
    for tool in steps {
        let mut next = BTreeSet::new();
        rows.clear();
        for id in frontier {
            let response = query(
                tool,
                json!({"root":root,"id":id,"depth":if tool=="find_tests"{3}else{1}}),
            )?;
            truncated |= response["truncated"] == true;
            for edge in response["links"].as_array().ok_or("Missing graph links")? {
                let node = &edge["node"];
                let target = node["id"].as_u64().ok_or("Missing graph ID")?;
                next.insert(target);
                rows.push(json!([
                    target,
                    node["name"],
                    node["file"],
                    node["line"],
                    edge["type"],
                    edge["via"],
                    edge["depth"]
                ]));
            }
        }
        frontier = next;
        if frontier.is_empty() {
            break;
        }
    }
    m.limited |= truncated;
    Ok(
        json!({"seed":seed,"columns":["id","name","file","line","type","via","depth"],"rows":rows,"truncated":truncated}),
    )
}

#[test]
fn closed_operations() {
    for steps in [
        json!([]),
        json!("tests"),
        json!(["callers", "remember_decision"]),
        json!([{"root":"/"}]),
        json!(["tests", "tests", "tests", "tests", "tests"]),
    ] {
        assert!(operations(&json!({"steps":steps})).is_err());
    }
    assert_eq!(
        operations(&json!({"steps":["callees","tests"]})).unwrap(),
        ["trace_flow", "find_tests"]
    );
}
