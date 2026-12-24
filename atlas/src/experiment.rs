// Ephemeral state. Never store source, message text or provider credentials.
use crate::query::App;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct Experiment {
    pub priority: Option<(String, String)>,
    pub wake: bool,
    checks: u64,
    refreshes: u64,
    blocked: u64,
    pub promoted: u64,
    pub usage: [u64; 5],
}
impl Experiment {
    pub fn status(&self) -> Value {
        let [calls, input, output, read, write] = self.usage;
        json!({"checks":self.checks,"refreshes":self.refreshes,"blocked":self.blocked,
            "promoted":self.promoted,"usage":{"calls":calls,"input":input,"output":output,"read":read,"write":write}})
    }
}
pub(crate) fn enabled(settings: &Value) -> bool {
    settings["experimental"] == true
        && matches!(settings["profile"].as_str(), None | Some("balanced"))
}

impl App {
    pub(crate) fn verified(&mut self, a: &Value, tool: &str) -> Result<Value, String> {
        let root = a["root"].as_str().ok_or("Select root")?;
        let mut stale = None;
        let mut result = self.query_inner(a, tool, Some(&mut stale));
        if let Some(crate::query::StaleSymbol { path, name }) = stale.take() {
            let graph = self.graphs.get_mut(root).ok_or("Unknown project")?;
            self.experiment.refreshes += 1;
            let changed = graph.scan(root, Some(&HashSet::from([path.clone()])));
            self.experiment.wake |= !changed.is_empty();
            if graph.files.contains_key(&path) {
                result = self.query_inner(a, tool, Some(&mut stale));
            }
            let same_target = result.as_ref().is_ok_and(|v| {
                let node = if tool == "get_symbol" {
                    &v["symbol"]
                } else {
                    &v["primary"]
                };
                node["file"] == path && node["name"] == name && v["source"].is_string()
            });
            if stale.is_some() || !same_target {
                self.experiment.blocked += 1;
                return Err(
                    "Source changed during lookup. Search again for the current symbol.".into(),
                );
            }
        }
        let v = result?;
        if v["source"].is_string() {
            self.experiment.checks += 1;
            let graph = &self.graphs[root];
            if let Some(path) = v["dependencies"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|r| r["type"] != "contains")
                .filter_map(|r| r["node"]["file"].as_str())
                .find(|p| {
                    graph.pending_files.contains(*p) || graph.pending_functions.contains_key(*p)
                })
            {
                self.experiment.priority = Some((root.to_owned(), path.to_owned()));
                self.experiment.wake = true;
            }
        }
        Ok(v)
    }
}
