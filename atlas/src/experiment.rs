// Ephemeral state. Never store source, message text or provider credentials.
use crate::query::App;
use serde_json::{Value, json};
use std::collections::HashSet;

// Keep only the most recent session/model/mode combinations, without prompts or raw IDs.
#[derive(Default, serde::Serialize)]
struct Run {
    root: String,
    tag: String,
    model: String,
    reuse: bool,
    snapshots: bool,
    guarded: bool,
    history: bool,
    history_before: u64,
    history_after: u64,
    history_results: u64,
    history_suites: u64,
    history_ranges: u64,
    snapshot_tokens: u64,
    snapshot_base: u64,
    snapshot_visible: u64,
    snapshot_standard: u64,
    calls: u64,
    input: u64,
    output: u64,
    read: u64,
    write: u64,
    reads: u64,
    greps: u64,
    bash: u64,
    duplicates: u64,
    ranges: u64,
    reused_lines: u64,
    reused_symbols: u64,
    bytes: u64,
    compactions: u64,
    tests: u64,
    test_failures: u64,
    context_hits: u64,
    atlas_calls: u64,
    other_calls: u64,
    elapsed_ms: u64,
}

#[derive(Default)]
pub(crate) struct Experiment {
    pub priority: Option<(String, String)>,
    pub wake: bool,
    checks: u64,
    refreshes: u64,
    blocked: u64,
    pub promoted: u64,
    runs: Vec<Run>,
    pub(crate) splits: crate::split::Splits,
    pub usage: [u64; 5],
}
impl Experiment {
    pub(crate) fn sample(&mut self, root: String, p: &Value, sample: [u64; 5]) {
        for (total, delta) in self.usage.iter_mut().zip(sample) {
            *total = total.saturating_add(delta);
        }
        let Some(tag) = p["tag"]
            .as_str()
            .filter(|t| t.len() == 16 && t.bytes().all(|b| b.is_ascii_hexdigit()))
        else {
            return;
        };
        let Some(model) = p["model"].as_str().filter(|m| {
            m.len() <= 80
                && m.starts_with("deepseek")
                && m.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_/.".contains(&b))
        }) else {
            return;
        };
        let history = p["history"] == true;
        let guarded = p["guarded"] == true;
        let snapshots = p["snapshots"] == true;
        let reuse = p["reuse"] == true;
        let mut r = if let Some(i) = self.runs.iter().position(|r| {
            r.root == root
                && r.tag == tag
                && r.model == model
                && r.reuse == reuse
                && r.snapshots == snapshots
                && r.guarded == guarded
                && r.history == history
        }) {
            self.runs.remove(i)
        } else {
            Run {
                root,
                tag: tag.to_owned(),
                model: model.to_owned(),
                reuse,
                snapshots,
                guarded,
                history,
                ..Default::default()
            }
        };
        for (v, delta) in [
            &mut r.calls,
            &mut r.input,
            &mut r.output,
            &mut r.read,
            &mut r.write,
        ]
        .into_iter()
        .zip(sample)
        {
            *v = v.saturating_add(delta);
        }
        let observation = p["observe"] == true;
        for (v, key) in [
            (&mut r.reads, "reads"),
            (&mut r.greps, "greps"),
            (&mut r.bash, "bash"),
            (&mut r.duplicates, "duplicates"),
            (&mut r.ranges, "ranges"),
            (&mut r.reused_lines, "reusedLines"),
            (&mut r.reused_symbols, "reusedSymbols"),
            (&mut r.bytes, "bytes"),
            (&mut r.snapshot_tokens, "snapshotTokens"),
            (&mut r.snapshot_base, "snapshotBase"),
            (&mut r.snapshot_visible, "snapshotVisible"),
            (&mut r.snapshot_standard, "snapshotStandard"),
            (&mut r.compactions, "compactions"),
            (&mut r.tests, "tests"),
            (&mut r.test_failures, "testFailures"),
            (&mut r.context_hits, "contextHits"),
            (&mut r.atlas_calls, "atlasCalls"),
            (&mut r.other_calls, "otherCalls"),
        ] {
            if observation && !matches!(key, "compactions" | "tests" | "testFailures") {
                continue;
            }
            *v = v.saturating_add(p[key].as_u64().unwrap_or_default().min(100_000_000));
        }
        // The plugin reports elapsed time from the first observed session event;
        // repeated samples on later steps therefore update rather than add it.
        r.elapsed_ms = r.elapsed_ms.max(
            p["elapsedMs"]
                .as_u64()
                .unwrap_or_default()
                .min(7 * 24 * 60 * 60 * 1000),
        );
        if history
            && !observation
            && let (Some(before), Some(after)) =
                (p["historyBefore"].as_u64(), p["historyAfter"].as_u64())
            && after <= before
            && before <= 100_000_000
        {
            r.history_before = r.history_before.saturating_add(before);
            r.history_after = r.history_after.saturating_add(after);
            for (counter, key) in [
                (&mut r.history_results, "historyResults"),
                (&mut r.history_suites, "historySuites"),
                (&mut r.history_ranges, "historyRanges"),
            ] {
                *counter = counter.saturating_add(p[key].as_u64().unwrap_or_default().min(before));
            }
        }
        self.runs.insert(0, r);
        self.runs.truncate(128);
    }
    pub fn status(&self) -> Value {
        let [calls, input, output, read, write] = self.usage;
        json!({"splits":self.splits.stats(),"runs":self.runs,"checks":self.checks,"refreshes":self.refreshes,"blocked":self.blocked,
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

#[test]
fn usage_separates_modes_projects_and_models_and_bounds_history() {
    let mut x = Experiment::default();
    let mut p = json!({"tag":"0123456789abcdef","model":"deepseek-flash","reads":2});
    let sample = [1, 100, 10, 700, 0];
    x.sample("/a".into(), &p, sample);
    x.sample("/a".into(), &p, sample);
    assert_eq!(x.runs[0].reads, 4);
    p["compactions"] = json!(1);
    p["tests"] = json!(2);
    p["testFailures"] = json!(1);
    p["contextHits"] = json!(3);
    p["atlasCalls"] = json!(4);
    p["otherCalls"] = json!(5);
    p["elapsedMs"] = json!(9000);
    x.sample("/a".into(), &p, sample);
    p["elapsedMs"] = json!(4000);
    x.sample("/a".into(), &p, sample);
    assert_eq!(x.runs[0].compactions, 2);
    assert_eq!(x.runs[0].tests, 4);
    assert_eq!(x.runs[0].test_failures, 2);
    assert_eq!(x.runs[0].context_hits, 6);
    assert_eq!(x.runs[0].atlas_calls, 8);
    assert_eq!(x.runs[0].other_calls, 10);
    assert_eq!(x.runs[0].elapsed_ms, 9000);
    x.sample("/b".into(), &p, sample);
    p["reuse"] = json!(true);
    x.sample("/b".into(), &p, sample);
    p["model"] = json!("deepseek-pro");
    x.sample("/b".into(), &p, sample);
    assert_eq!(x.runs.len(), 4);
    assert_eq!(x.usage, [7, 700, 70, 4900, 0]);
    for i in 0..130 {
        p["tag"] = json!(format!("{i:016x}"));
        x.sample("/a".into(), &p, sample);
    }
    assert_eq!(x.runs.len(), 128);
    assert_eq!(x.runs.last().unwrap().tag, "0000000000000002");
}

#[test]
fn history_usage_is_separate_and_rejects_impossible_reductions() {
    let mut x = Experiment::default();
    let mut p = json!({"tag":"0123456789abcdef","model":"deepseek-flash","historyBefore":900,"historyAfter":400,"historyRanges":1,"historyResults":1});
    let sample = [1, 100, 10, 700, 0];
    x.sample("/a".into(), &p, sample);
    p["history"] = json!(true);
    x.sample("/a".into(), &p, sample);
    x.sample("/a".into(), &p, sample);
    let mut observation = p.clone();
    observation["observe"] = json!(true);
    observation["tests"] = json!(1);
    observation["snapshotTokens"] = json!(123);
    x.sample("/a".into(), &observation, [0; 5]);
    assert_eq!(x.runs[0].tests, 1);
    assert_eq!(x.runs[0].snapshot_tokens, 0);
    p["historyAfter"] = json!(1000);
    x.sample("/a".into(), &p, sample);
    assert_eq!(x.runs.len(), 2);
    assert_eq!(x.runs[1].history_before, 0);
    assert_eq!(x.runs[0].history_before, 1800);
    assert_eq!(x.runs[0].history_after, 800);
    assert_eq!(x.runs[0].history_ranges, 2);
}
