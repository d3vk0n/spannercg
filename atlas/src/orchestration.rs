//! Persistent multi-model work coordination.
//!
//! The graph-owning thread is the only writer. A workflow stores the explicit
//! requirement and links to ordinary Atlas team cards; source code and full
//! model conversations are never copied here.
use crate::{
    index,
    model::{count, fit},
    query::App,
    routing, team,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const DEFAULT_BUDGET: usize = 2200;
const MAX_BUDGET: usize = 6000;
const MAX_WORKFLOWS: usize = 24;
const MAX_PLAN: usize = 12;

pub(crate) struct Reply {
    pub text: String,
    pub full_tokens: usize,
}

#[derive(Serialize, Deserialize, Clone)]
struct Workflow {
    id: String,
    title: String,
    requirement: String,
    acceptance: String,
    size: String,
    tasks: Vec<String>,
    fingerprint: String,
    created: u64,
    updated: u64,
}

#[derive(Clone)]
struct PlanItem {
    key: String,
    title: String,
    acceptance: String,
    size: String,
    depends: Vec<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn path(root: &str) -> String {
    format!("data/{}/orchestration.json", index::hash(root))
}

fn read(root: &str) -> Result<Vec<Workflow>, String> {
    match std::fs::read(path(root)) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("Cannot read Atlas workflows: {e}"))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.to_string()),
    }
}

fn store(root: &str, workflows: &[Workflow]) -> Result<(), String> {
    let bytes = serde_json::to_vec(workflows).map_err(|e| e.to_string())?;
    index::atomic(Path::new(&path(root)), &bytes).map_err(|e| e.to_string())
}

fn new_id() -> Result<String, String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|_| "Random ID unavailable".to_string())?;
    Ok(format!("{:016x}", u64::from_le_bytes(bytes)))
}

fn root<'a>(app: &App, a: &'a Value) -> Result<&'a str, String> {
    a["root"]
        .as_str()
        .filter(|root| app.graphs.contains_key(*root))
        .ok_or_else(|| "Unknown project".into())
}

fn budget(a: &Value) -> usize {
    a["budget"]
        .as_u64()
        .map(|v| v as usize)
        .unwrap_or(DEFAULT_BUDGET)
        .clamp(512, MAX_BUDGET)
}

fn one_line(s: &str, max: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

fn required_clean(a: &Value, key: &str, max: usize) -> Result<String, String> {
    let s = a[key].as_str().unwrap_or("").trim();
    if s.is_empty() || s.chars().count() > max {
        return Err(format!("Expected {key} (1–{max} characters)"));
    }
    Ok(s.to_owned())
}

fn optional_clean(a: &Value, key: &str, max: usize) -> Result<Option<String>, String> {
    match a[key].as_str() {
        Some(s) if !s.trim().is_empty() && s.chars().count() > max => {
            Err(format!("Expected {key} to have at most {max} characters"))
        }
        Some(s) if !s.trim().is_empty() => Ok(Some(s.trim().to_owned())),
        _ => Ok(None),
    }
}

fn size_value(a: &Value, default: &str) -> Result<String, String> {
    match a["size"].as_str() {
        Some(s @ ("small" | "normal" | "large")) => Ok(s.to_owned()),
        Some(_) => Err("Unknown size".into()),
        None => Ok(default.to_owned()),
    }
}

fn task_details(app: &mut App, root: &str, id: &str) -> Result<Value, String> {
    team::command(app, &json!({"root":root,"action":"list","task":id}))
}

fn workflow_tasks(app: &mut App, root: &str, wf: &Workflow) -> Result<Vec<Value>, String> {
    let mut tasks = vec![];
    for id in &wf.tasks {
        match task_details(app, root, id) {
            Ok(task) => tasks.push(task),
            // Team cards are evicted only after they are closed. Keep an old
            // workflow resumable instead of failing every other workflow.
            Err(e) if e == "Unknown task" => tasks.push(json!({
                "id":id,
                "title":"Card no longer stored locally",
                "acceptance":"",
                "owner":"",
                "stages":[],
                "stage":0,
                "state":"done",
                "revision":0,
                "updated":0,
                "reports":[],
                "depends":[],
                "missing":true,
            })),
            Err(e) => return Err(e),
        }
    }
    Ok(tasks)
}

fn task_role(t: &Value) -> Option<&str> {
    if matches!(t["state"].as_str(), Some("done" | "cancelled")) {
        return None;
    }
    t["stages"]
        .get(t["stage"].as_u64()? as usize)
        .and_then(Value::as_str)
}

fn pick_next(tasks: &[Value]) -> (Option<&Value>, &'static str) {
    if let Some(task) = tasks.iter().find(|t| t["state"] == "running") {
        return (Some(task), "work");
    }
    if let Some(task) = tasks.iter().find(|t| t["state"] == "ready") {
        return (Some(task), "start");
    }
    if tasks
        .iter()
        .all(|t| matches!(t["state"].as_str(), Some("done" | "cancelled")))
    {
        return (None, "done");
    }
    let waiting = tasks
        .iter()
        .find(|t| matches!(t["state"].as_str(), Some("blocked" | "waiting")));
    (waiting, "blocked")
}

fn next_note(action: &str, role: Option<&str>) -> String {
    match action {
        "start" => {
            "Start this task with atlas_report action=start, its current revision and your actual owner. If the acceptance text is generic, refine title/acceptance on the first start.".into()
        }
        "work" => match role {
            Some("qa" | "reviewer") => {
                "Do this verification stage. Run atlas_verify for deterministic local checks; it does not execute tests. Run the relevant project tests separately, then call atlas_report with pass, block or rework and concrete evidence. Never claim a test you did not run.".into()
            }
            _ => {
                "Do this role, make the scoped change and run the relevant tests. Then call atlas_report with pass or block and concrete evidence; only QA or reviewer may request rework. Never claim a test you did not run.".into()
            }
        },
        "blocked" => {
            "The next task is waiting or blocked. Read its latest report and dependencies; resolve the concrete blocker, then continue with atlas_report using the current revision.".into()
        }
        _ => {
            "All tasks are closed. Check the user's request and summarize the outcome. Use atlas_resume for a fresh handoff to another model.".into()
        }
    }
}

fn add_plan(out: &mut Value, tasks: &[Value]) {
    out["plan"] = json!(
        tasks
            .iter()
            .map(|t| {
                let mut row = json!({
                    "task": t["id"],
                    "title": t["title"],
                    "state": t["state"],
                    "role": task_role(t),
                    "owner": t["owner"],
                    "revision": t["revision"],
                    "depends": t["depends"],
                });
                if t["missing"] == true {
                    row["missing"] = json!(true);
                }
                row
            })
            .collect::<Vec<_>>()
    );
}

fn add_step(out: &mut Value, task: Option<&Value>, action: &str) {
    let Some(t) = task else {
        out["step"] = Value::Null;
        out["action"] = json!(action);
        out["next"] = json!(next_note(action, None));
        return;
    };
    let role = task_role(t);
    let mut step = json!({
        "task": t["id"],
        "title": t["title"],
        "acceptance": t["acceptance"],
        "state": t["state"],
        "role": role,
        "owner": t["owner"],
        "revision": t["revision"],
        "depends": t["depends"],
    });
    if let Some(last) = t["reports"].as_array().and_then(|r| r.last()) {
        step["last_report"] = json!({
            "role": last["role"],
            "action": last["action"],
            "owner": last["owner"],
            "evidence": last["evidence"],
            "at": last["at"],
        });
    }
    out["step"] = step;
    out["action"] = json!(action);
    out["next"] = json!(next_note(action, role));
}

fn node_ref(n: &Value) -> Value {
    json!({
        "id": n["id"],
        "name": n["name"],
        "kind": n["kind"],
        "file": n["file"],
        "line": n["line"],
        "signature": n["signature"],
        "test": n["test"],
    })
}

fn prepare_context(app: &mut App, root: &str, wf: &Workflow, task: &Value) -> Value {
    let query = format!(
        "{} {}",
        task["title"].as_str().unwrap_or_default(),
        wf.requirement
    );
    let query: String = query.chars().take(1600).collect();
    let mut args = json!({"root":root,"q":query,"depth":2,"_alternatives":4});
    if let Some(id) = task["symbol"].as_u64() {
        args["id"] = json!(id);
    }
    let mut out = json!({});
    let Ok(ctx) = app.query(&args, "get_task_context") else {
        return out;
    };
    let mut tests = vec![];
    if let Some(id) = ctx["primary"]["id"].as_u64() {
        let f = json!({"root":root,"q":query,"id":id,"depth":2});
        if let Ok(found) = app.query(&f, "find_tests")
            && let Some(links) = found["links"].as_array()
        {
            for link in links {
                let n = &link["node"];
                if n.is_object() {
                    tests.push(json!({
                        "name": n["name"],
                        "file": n["file"],
                        "line": n["line"],
                        "kind": n["kind"],
                        "test": n["test"],
                    }));
                }
            }
        }
    }
    tests.truncate(8);
    if let Some(p) = ctx["primary"].as_object() {
        out["primary"] = node_ref(&Value::Object(p.clone()));
    }
    if let Some(a) = ctx["alternatives"].as_array() {
        out["alternatives"] = json!(a.iter().take(4).map(node_ref).collect::<Vec<_>>());
    }
    if let Some(deps) = ctx["dependencies"].as_array() {
        out["dependencies"] = json!(
            deps.iter()
                .take(8)
                .filter_map(|d| d["node"].as_object().map(|n| {
                    json!({
                        "via": d["via"],
                        "type": d["type"],
                        "depth": d["depth"],
                        "name": n["name"],
                        "file": n["file"],
                        "line": n["line"],
                    })
                }))
                .collect::<Vec<_>>()
        );
    }
    if !tests.is_empty() {
        out["tests"] = json!(tests);
    }
    if let Some(a) = ctx["api_links"].as_array().filter(|a| !a.is_empty()) {
        out["api_links"] = json!(a.iter().take(4).collect::<Vec<_>>());
    }
    for key in ["architecture", "source"] {
        if ctx[key].is_string() {
            out[key] = ctx[key].clone();
        }
    }
    let changes = match app.query(&json!({"root":root,"q":""}), "review_changes") {
        Ok(Value::Array(files)) => {
            let mut rows = vec![];
            for f in files.iter().take(12) {
                let symbols = f["symbols"].as_array();
                let mut risks = vec![];
                if let Some(symbols) = symbols {
                    for s in symbols {
                        let incompat = s["possible_incompatible_count"].as_u64().unwrap_or(0);
                        let untested =
                            matches!(s["change"].as_str(), Some("signature" | "removed"))
                                && s["related_tests_count"].as_u64().unwrap_or(0) == 0;
                        if incompat > 0 || untested {
                            risks.push(json!({
                                "name": s["name"],
                                "change": s["change"],
                                "line": s["line"],
                                "possible_incompatible": incompat,
                                "untested_interface_change": untested,
                            }));
                        }
                    }
                }
                let mut row = json!({
                    "file": f["file"],
                    "status": f["status"],
                    "symbols": symbols.map_or(0, Vec::len),
                });
                if f["parse_errors"] == true {
                    row["parse_errors"] = json!(true);
                }
                if f.get("skipped").is_some() && f["skipped"].is_string() {
                    row["not_analyzed"] = json!(true);
                }
                if !risks.is_empty() {
                    risks.truncate(3);
                    row["risks"] = json!(risks);
                }
                rows.push(row);
            }
            rows
        }
        _ => vec![],
    };
    if !changes.is_empty() {
        out["changes"] = json!(changes);
    }
    out
}

fn shrink_arrays(v: &mut Value, budget: usize, tok: &tokenizers::Tokenizer) {
    for key in [
        "alternatives",
        "dependencies",
        "tests",
        "api_links",
        "changes",
        "changed",
        "issues",
        "plan",
    ] {
        loop {
            if count(tok, &v.to_string()) <= budget {
                return;
            }
            let Some(items) = v.get_mut(key).and_then(Value::as_array_mut) else {
                break;
            };
            if items.is_empty() {
                break;
            }
            items.truncate(items.len() / 2);
        }
    }
}

fn limit(tok: &tokenizers::Tokenizer, mut v: Value, budget: usize) -> String {
    if count(tok, &v.to_string()) <= budget {
        return v.to_string();
    }
    if let Some(requirement) = v["requirement"].as_str().map(str::to_owned) {
        v["requirement"] = json!(fit(tok, &requirement, budget / 3));
    }
    if count(tok, &v.to_string()) <= budget {
        v["truncated"] = json!(true);
        if count(tok, &v.to_string()) <= budget {
            return v.to_string();
        }
    }
    if let Some(s) = v["architecture"].as_str().map(str::to_owned) {
        v["architecture"] = json!(fit(tok, &s, (budget / 8).max(40)));
    }
    if let Some(s) = v["source"].as_str().map(str::to_owned) {
        v["source"] = json!(fit(tok, &s, (budget / 4).max(80)));
    }
    shrink_arrays(&mut v, budget, tok);
    if count(tok, &v.to_string()) > budget {
        shrink_arrays(&mut v, budget * 4 / 5, tok);
    }
    if count(tok, &v.to_string()) <= budget {
        v["truncated"] = json!(true);
        if count(tok, &v.to_string()) <= budget {
            return v.to_string();
        }
    }
    if budget > 1024
        && let Some(s) = v["requirement"].as_str().map(str::to_owned)
    {
        v["requirement"] = json!(fit(tok, &s, budget / 6));
    }
    v["truncated"] = json!(true);
    if count(tok, &v.to_string()) <= budget {
        return v.to_string();
    }
    essential(tok, &v, budget)
}

fn essential(tok: &tokenizers::Tokenizer, v: &Value, budget: usize) -> String {
    let flow = v.get("workflow").is_some() && v.get("action").is_some();
    let mut core = if flow {
        let mut step = v["step"].clone();
        if step.is_object() {
            for key in ["title", "acceptance"] {
                if let Some(text) = step[key].as_str().map(str::to_owned) {
                    step[key] = json!(fit(tok, &text, (budget / 8).max(24)));
                }
            }
            if let Some(last) = step["last_report"].as_object_mut()
                && let Some(text) = last.get("evidence").and_then(Value::as_str)
            {
                let text = fit(tok, text, (budget / 10).max(16));
                last.insert("evidence".into(), json!(text));
            }
        }
        json!({
            "workflow":v["workflow"],
            "goal":v["goal"],
            "size":v["size"],
            "state":v["state"],
            "action":v["action"],
            "next":v["next"],
            "step":step,
            "truncated":true,
        })
    } else if v.get("ok").is_some() {
        json!({
            "ok":v["ok"],
            "issues":v["issues"],
            "issues_total":v["issues_total"],
            "changed":v["changed"],
            "changed_files_total":v["changed_files_total"],
            "tests_executed":v["tests_executed"],
            "hint":v["hint"],
            "truncated":true,
        })
    } else {
        return json!({"truncated":true,"hint":"Increase token_budget"}).to_string();
    };
    if count(tok, &core.to_string()) <= budget {
        return core.to_string();
    }
    if flow {
        if let Some(text) = core["next"].as_str().map(str::to_owned) {
            core["next"] = json!(fit(tok, &text, (budget / 3).max(24)));
        }
        if let Some(text) = core["goal"].as_str().map(str::to_owned) {
            core["goal"] = json!(fit(tok, &text, (budget / 8).max(16)));
        }
        if core["step"].is_object() {
            let step = &core["step"];
            core["step"] = json!({
                "task":step["task"],
                "title":step["title"],
                "acceptance":step["acceptance"],
                "state":step["state"],
                "role":step["role"],
                "owner":step["owner"],
                "revision":step["revision"],
            });
        }
    } else {
        for key in ["issues", "changed"] {
            while count(tok, &core.to_string()) > budget
                && core
                    .get(key)
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
            {
                if let Some(items) = core.get_mut(key).and_then(Value::as_array_mut) {
                    items.truncate(items.len() / 2);
                }
            }
        }
        if let Some(text) = core["hint"].as_str().map(str::to_owned) {
            core["hint"] = json!(fit(tok, &text, (budget / 3).max(24)));
        }
    }
    if count(tok, &core.to_string()) <= budget {
        return core.to_string();
    }
    json!({
        "workflow":core["workflow"],
        "state":core["state"],
        "action":core["action"],
        "step":core["step"],
        "ok":core["ok"],
        "truncated":true,
        "hint":"Increase token_budget for context or details.",
    })
    .to_string()
}

fn view(app: &mut App, root: &str, wf: &Workflow, history: bool) -> Result<Value, String> {
    let tasks = workflow_tasks(app, root, wf)?;
    let (task, action) = pick_next(&tasks);
    let updated = tasks
        .iter()
        .filter_map(|t| t["updated"].as_u64())
        .max()
        .unwrap_or(0)
        .max(wf.updated);
    let mut out = json!({
        "workflow": wf.id,
        "goal": wf.title,
        "requirement": wf.requirement,
        "acceptance": wf.acceptance,
        "size": wf.size,
        "state": if action == "done" { "done" } else if action == "blocked" { "blocked" } else { "active" },
        "updated": updated,
    });
    add_plan(&mut out, &tasks);
    add_step(&mut out, task, action);
    if let Some(task) = task {
        let ctx = prepare_context(app, root, wf, task);
        if let Some(obj) = ctx.as_object() {
            for (key, value) in obj {
                out[key.as_str()] = value.clone();
            }
        }
    }
    if history {
        let mut reports = vec![];
        for task in &tasks {
            if let Some(last) = task["reports"].as_array().and_then(|r| r.last()) {
                let mut row = json!({
                    "role": last["role"],
                    "action": last["action"],
                    "owner": last["owner"],
                    "evidence": one_line(last["evidence"].as_str().unwrap_or(""), 240),
                    "at": last["at"],
                });
                if let Some(model) = last["model"].as_str() {
                    row["model"] = json!(model);
                }
                reports.push(row);
            }
        }
        reports.sort_by_key(|r| std::cmp::Reverse(r["at"].as_u64().unwrap_or(0)));
        reports.truncate(6);
        if !reports.is_empty() {
            out["history"] = json!(reports);
        }
        let mut models: BTreeMap<String, [u64; 4]> = BTreeMap::new();
        for task in &tasks {
            for report in task["reports"].as_array().into_iter().flatten() {
                let Some(model) = report["model"].as_str().filter(|m| !m.is_empty()) else {
                    continue;
                };
                let entry = models.entry(model.to_owned()).or_default();
                entry[0] += 1;
                match report["action"].as_str() {
                    Some("pass") => entry[1] += 1,
                    Some("block") => entry[2] += 1,
                    Some("rework") => entry[3] += 1,
                    _ => {}
                }
            }
        }
        if !models.is_empty() {
            out["models"] = json!(
                models
                    .into_iter()
                    .take(8)
                    .map(|(model, [reports, passed, blocked, reworked])| json!({
                        "model": model,
                        "reports": reports,
                        "passed": passed,
                        "blocked": blocked,
                        "reworked": reworked,
                    }))
                    .collect::<Vec<_>>()
            );
        }
    }
    Ok(out)
}

fn reply(app: &App, value: Value, budget: usize) -> Reply {
    let full_tokens = count(&app.tok, &value.to_string());
    let text = limit(&app.tok, value, budget);
    Reply { text, full_tokens }
}

fn is_closed(app: &mut App, root: &str, wf: &Workflow) -> Result<bool, String> {
    for id in &wf.tasks {
        match task_details(app, root, id) {
            Ok(task) => {
                if !matches!(task["state"].as_str(), Some("done" | "cancelled")) {
                    return Ok(false);
                }
            }
            // Team cards can be evicted after they are closed. A workflow
            // must not block every other workflow when that happens.
            Err(e) if e == "Unknown task" => {}
            Err(e) => return Err(e),
        }
    }
    Ok(true)
}

fn find_workflow(workflows: &[Workflow], id: &str) -> Result<usize, String> {
    workflows
        .iter()
        .position(|w| w.id == id)
        .ok_or_else(|| "Unknown Atlas workflow".into())
}

fn latest_workflow(
    app: &mut App,
    root: &str,
    workflows: &[Workflow],
    id: Option<&str>,
) -> Result<usize, String> {
    if let Some(id) = id {
        return find_workflow(workflows, id);
    }
    let mut best: Option<(usize, u64)> = None;
    for (i, wf) in workflows.iter().enumerate() {
        let tasks = workflow_tasks(app, root, wf)?;
        let active = tasks
            .iter()
            .any(|t| !matches!(t["state"].as_str(), Some("done" | "cancelled")));
        if active {
            let updated = tasks
                .iter()
                .filter_map(|t| t["updated"].as_u64())
                .max()
                .unwrap_or(0)
                .max(wf.updated);
            if best.is_none_or(|(_, seen)| updated >= seen) {
                best = Some((i, updated));
            }
        }
    }
    if let Some((i, _)) = best {
        return Ok(i);
    }
    workflows
        .len()
        .checked_sub(1)
        .ok_or_else(|| "No Atlas workflows for this project; call atlas_orchestrate first".into())
}

fn parse_plan(
    a: &Value,
    requirement: &str,
    default_title: &str,
    default_acceptance: &str,
    default_size: &str,
) -> Result<Vec<PlanItem>, String> {
    let plan = match a.get("plan") {
        None | Some(Value::Null) => {
            return Ok(vec![PlanItem {
                key: "main".into(),
                title: default_title.into(),
                acceptance: default_acceptance.into(),
                size: default_size.into(),
                depends: vec![],
            }]);
        }
        Some(Value::Array(items)) => items,
        Some(_) => return Err("plan must be an array".into()),
    };
    if plan.is_empty() || plan.len() > MAX_PLAN {
        return Err(format!("plan must contain 1–{MAX_PLAN} tasks"));
    }
    let mut explicit = HashSet::new();
    for item in plan {
        if let Some(key) = item["key"].as_str().filter(|key| !key.is_empty()) {
            if key.chars().count() > 32
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            {
                return Err("Plan keys must be 1–32 ASCII letters, digits, '.', '_' or '-'".into());
            }
            if !explicit.insert(key.to_owned()) {
                return Err("Plan keys must be unique".into());
            }
        }
    }
    let mut items = Vec::with_capacity(plan.len());
    for (i, item) in plan.iter().enumerate() {
        let key = item["key"]
            .as_str()
            .filter(|key| !key.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let mut candidate = format!("t{}", i + 1);
                let mut suffix = 1;
                while explicit.contains(&candidate) {
                    suffix += 1;
                    candidate = format!("t{}-{suffix}", i + 1);
                }
                candidate
            });
        let raw_title = item["title"].as_str().unwrap_or("").trim();
        if raw_title.is_empty() || raw_title.chars().count() > 160 {
            return Err(format!(
                "Plan item {} needs title (1–160 characters)",
                i + 1
            ));
        }
        let title = one_line(raw_title, 160);
        let acceptance = match item["acceptance"].as_str().filter(|s| !s.trim().is_empty()) {
            Some(s) if s.chars().count() > 360 => {
                return Err(format!(
                    "Plan item {} acceptance must have at most 360 characters",
                    i + 1
                ));
            }
            Some(s) => one_line(s, 360),
            None => one_line(
                &format!("Complete the subtask and record verification evidence: {title}"),
                360,
            ),
        };
        let size = size_value(item, default_size)?;
        let depends = match item.get("depends") {
            None | Some(Value::Null) => vec![],
            Some(Value::Array(deps)) if deps.len() <= 12 => deps
                .iter()
                .map(|d| {
                    d.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| "Plan dependencies must be strings".into())
                })
                .collect::<Result<Vec<_>, String>>()?,
            Some(_) => return Err("A plan task may have at most 12 dependencies".into()),
        };
        items.push(PlanItem {
            key,
            title,
            acceptance,
            size,
            depends,
        });
    }
    let _ = requirement;
    order_plan(&items)?;
    Ok(items)
}

fn order_plan(items: &[PlanItem]) -> Result<Vec<usize>, String> {
    let keys: HashMap<&str, usize> = items
        .iter()
        .enumerate()
        .map(|(i, item)| (item.key.as_str(), i))
        .collect();
    for item in items {
        for dependency in &item.depends {
            if !keys.contains_key(dependency.as_str()) {
                return Err(format!(
                    "Plan dependency '{}' does not name a plan task",
                    dependency
                ));
            }
        }
    }
    let mut order = vec![];
    let mut done = HashSet::new();
    while order.len() < items.len() {
        let mut added = false;
        for (i, item) in items.iter().enumerate() {
            if done.contains(&i) {
                continue;
            }
            if item
                .depends
                .iter()
                .all(|key| done.contains(&keys[key.as_str()]))
            {
                order.push(i);
                done.insert(i);
                added = true;
                break;
            }
        }
        if !added {
            return Err("Plan dependencies contain a cycle".into());
        }
    }
    Ok(order)
}

fn cleanup(app: &mut App, root: &str, created: &[Value]) {
    for task in created.iter().rev() {
        let _ = team::command(
            app,
            &json!({
                "root":root,
                "action":"cancel",
                "task":task["task"],
                "revision":task["revision"],
                "evidence":"Orchestration setup was rolled back",
            }),
        );
    }
}

fn start(app: &mut App, a: &Value) -> Result<Reply, String> {
    let root = root(app, a)?.to_owned();
    if !team::enabled() {
        return Err("Team disabled".into());
    }
    let requirement = required_clean(a, "task", 4000)?;
    let normalized = requirement
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let fingerprint = index::hash(&format!("atlas-workflow-v1:{normalized}"));
    let mut workflows = read(&root)?;
    let attached = if let Some(card) = a["card"].as_str() {
        if let Some(idx) = workflows
            .iter()
            .position(|wf| wf.tasks.iter().any(|id| id == card))
        {
            if is_closed(app, &root, &workflows[idx])? {
                return Err("The card's workflow is closed. Create a new task.".into());
            }
            let mut value = view(app, &root, &workflows[idx], false)?;
            value["reused"] = json!(true);
            return Ok(reply(app, value, budget(a)));
        }
        let task = task_details(app, &root, card)?;
        if matches!(task["state"].as_str(), Some("done" | "cancelled")) {
            return Err("The card is already closed. Create a new task.".into());
        }
        if a.get("plan").is_some_and(|v| !v.is_null()) {
            return Err("card cannot be combined with plan".into());
        }
        Some(task)
    } else {
        None
    };
    if attached.is_none() && a["force"] != true {
        for i in (0..workflows.len()).rev() {
            if workflows[i].fingerprint == fingerprint && !is_closed(app, &root, &workflows[i])? {
                let mut value = view(app, &root, &workflows[i], false)?;
                value["reused"] = json!(true);
                return Ok(reply(app, value, budget(a)));
            }
        }
    }
    let size = if let Some(task) = &attached {
        if task["stages"]
            .as_array()
            .is_some_and(|stages| stages.iter().any(|s| s == "analyst"))
        {
            "large".to_owned()
        } else if task["stages"]
            .as_array()
            .is_some_and(|stages| stages.iter().any(|s| s == "architect"))
        {
            "normal".to_owned()
        } else {
            "small".to_owned()
        }
    } else {
        match a["size"].as_str() {
            Some("small" | "normal" | "large") => size_value(a, "normal")?,
            Some(_) => return Err("Unknown size".into()),
            None => routing::classify(&requirement)
                .unwrap_or("normal")
                .to_owned(),
        }
    };
    let id = new_id()?;
    let default_title = format!("Atlas · {size} · {}", &id[..6]);
    let title = optional_clean(a, "title", 160)?.unwrap_or_else(|| {
        attached
            .as_ref()
            .and_then(|t| t["title"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or(default_title)
    });
    let default_acceptance = if let Some(task) = &attached {
        task["acceptance"].as_str().unwrap_or_default().to_owned()
    } else {
        format!(
            "Complete and verify the requested change: {}",
            one_line(&requirement, 240)
        )
    };
    let acceptance = optional_clean(a, "acceptance", 360)?.unwrap_or(default_acceptance);
    let plan = if attached.is_some() {
        vec![PlanItem {
            key: "main".into(),
            title: title.clone(),
            acceptance: acceptance.clone(),
            size: size.clone(),
            depends: vec![],
        }]
    } else {
        parse_plan(a, &requirement, &title, &acceptance, &size)?
    };
    let mode = a["mode"].as_str().unwrap_or("auto");
    if !matches!(mode, "auto" | "plan") {
        return Err("Unknown mode; use auto, plan or atlas_resume".into());
    }
    if attached.is_none() && mode == "plan" && a["plan"].is_null() {
        return Err("mode=plan requires a plan array".into());
    }
    if attached.is_some() && mode == "plan" {
        return Err("mode=plan cannot be used with an attached card".into());
    }
    let order = order_plan(&plan)?;
    if workflows.len() >= MAX_WORKFLOWS {
        let mut removable = None;
        for (i, wf) in workflows.iter().enumerate() {
            if is_closed(app, &root, wf)? {
                removable = Some(i);
                break;
            }
        }
        match removable {
            Some(i) => {
                workflows.remove(i);
            }
            None => {
                return Err(
                    "Atlas workflow limit reached; close an existing workflow first".into(),
                );
            }
        }
    }
    let mut created = vec![];
    let mut ids = vec![String::new(); plan.len()];
    if let Some(task) = &attached {
        ids[0] = task["id"].as_str().unwrap_or_default().to_owned();
    }
    for i in order {
        if attached.is_some() {
            break;
        }
        let item = &plan[i];
        let depends: Vec<String> = item
            .depends
            .iter()
            .filter_map(|key| {
                plan.iter()
                    .position(|p| &p.key == key)
                    .map(|j| ids[j].clone())
            })
            .collect();
        let result = match team::command(
            app,
            &json!({
                "root":root,
                "action":"create",
                "title":item.title,
                "acceptance":item.acceptance,
                "size":item.size,
                "depends":depends,
            }),
        ) {
            Ok(v) => v,
            Err(e) => {
                cleanup(app, &root, &created);
                return Err(e);
            }
        };
        ids[i] = result["task"].as_str().unwrap_or_default().to_owned();
        created.push(result);
    }
    if ids.iter().any(String::is_empty) {
        cleanup(app, &root, &created);
        return Err("Cannot create workflow tasks".into());
    }
    let workflow = Workflow {
        id,
        title,
        requirement,
        acceptance,
        size,
        tasks: ids,
        fingerprint,
        created: now(),
        updated: now(),
    };
    workflows.push(workflow.clone());
    store(&root, &workflows)?;
    let mut value = view(app, &root, &workflow, false)?;
    value["created"] = json!(created.len());
    value["attached"] = json!(attached.is_some());
    value["reused"] = json!(false);
    Ok(reply(app, value, budget(a)))
}

fn report(app: &mut App, a: &Value) -> Result<Reply, String> {
    let root = root(app, a)?.to_owned();
    if !team::enabled() {
        return Err("Team disabled".into());
    }
    let task = a["task"].as_str().ok_or("Expected task ID")?;
    let mut workflows = read(&root)?;
    let idx = if let Some(id) = a["workflow"].as_str() {
        let i = find_workflow(&workflows, id)?;
        if !workflows[i].tasks.iter().any(|id| id == task) {
            return Err("Task does not belong to this workflow".into());
        }
        i
    } else {
        workflows
            .iter()
            .position(|w| w.tasks.iter().any(|id| id == task))
            .ok_or("Task does not belong to an Atlas workflow. Use team_task for an older card.")?
    };
    let action = a["action"].as_str().unwrap_or("");
    if !matches!(action, "start" | "pass" | "block" | "rework" | "cancel") {
        return Err("Expected action: start, pass, block, rework or cancel".into());
    }
    let mut args = json!({"root":root,"action":action,"task":task,"revision":a["revision"]});
    for key in ["owner", "evidence", "title", "acceptance", "model"] {
        if !a[key].is_null() {
            args[key] = a[key].clone();
        }
    }
    let result = team::command(app, &args)?;
    if action == "start" && workflows[idx].tasks.len() == 1 {
        let updated_task = task_details(app, &root, task)?;
        if !a["title"].is_null()
            && let Some(title) = updated_task["title"].as_str()
        {
            workflows[idx].title = title.to_owned();
        }
        if !a["acceptance"].is_null()
            && let Some(acceptance) = updated_task["acceptance"].as_str()
        {
            workflows[idx].acceptance = acceptance.to_owned();
        }
    }
    workflows[idx].updated = now();
    store(&root, &workflows)?;
    let mut value = view(app, &root, &workflows[idx], false)?;
    value["reported"] = result["task"].clone();
    Ok(reply(app, value, budget(a)))
}

fn next(app: &mut App, a: &Value, history: bool) -> Result<Reply, String> {
    let root = root(app, a)?.to_owned();
    let workflows = read(&root)?;
    let idx = latest_workflow(app, &root, &workflows, a["workflow"].as_str())?;
    let value = view(app, &root, &workflows[idx], history)?;
    Ok(reply(app, value, budget(a)))
}

fn verify(app: &mut App, a: &Value) -> Result<Reply, String> {
    let root = root(app, a)?.to_owned();
    let workflows = read(&root)?;
    let idx = latest_workflow(app, &root, &workflows, a["workflow"].as_str())?;
    let wf = &workflows[idx];
    let tasks = workflow_tasks(app, &root, wf)?;
    let target_id = a["task"].as_str();
    let target = if let Some(id) = target_id {
        tasks
            .iter()
            .find(|t| t["id"] == id)
            .ok_or("Task does not belong to this workflow")?
    } else {
        tasks
            .iter()
            .find(|t| t["state"] == "running")
            .or_else(|| tasks.iter().find(|t| t["state"] == "ready"))
            .or_else(|| {
                tasks
                    .iter()
                    .find(|t| matches!(t["state"].as_str(), Some("blocked" | "waiting")))
            })
            .or_else(|| tasks.last())
            .ok_or("Workflow has no tasks")?
    };
    let mut issues: Vec<Value> = vec![];
    let mut changed: Vec<Value> = vec![];
    let mut changed_total = 0usize;
    match app.query(&json!({"root":root,"q":""}), "review_changes") {
        Ok(Value::Array(files)) => {
            changed_total = files.len();
            if files.is_empty() {
                issues.push(json!({"code":"no_tracked_changes","detail":"No tracked diff relative to HEAD was found."}));
            }
            for file in &files {
                let symbols = file["symbols"].as_array();
                let mut row = json!({
                    "file": file["file"],
                    "status": file["status"],
                    "symbols": symbols.map_or(0, Vec::len),
                });
                if file["parse_errors"] == true {
                    row["parse_errors"] = json!(true);
                    issues.push(json!({"code":"parse_errors","file":file["file"],"detail":"The parser reported an incomplete file."}));
                }
                if file.get("skipped").is_some() && file["skipped"].is_string() {
                    row["not_analyzed"] = json!(true);
                    issues.push(json!({
                        "code":"not_analyzed",
                        "file":file["file"],
                        "detail":format!(
                            "Not analyzed: {}.",
                            file["skipped"].as_str().unwrap_or("reason unavailable")
                        ),
                    }));
                }
                if file["partial"] == true {
                    issues.push(json!({
                        "code":"partial_review",
                        "file":file["file"],
                        "detail":"The local review omitted some files or dependents; inspect this area manually.",
                    }));
                }
                let mut risks = 0u64;
                let mut uncovered = 0u64;
                if let Some(symbols) = symbols {
                    for s in symbols {
                        let incompatible = s["possible_incompatible_count"].as_u64().unwrap_or(0);
                        let interface_change =
                            matches!(s["change"].as_str(), Some("signature" | "removed"));
                        let untested =
                            interface_change && s["related_tests_count"].as_u64().unwrap_or(0) == 0;
                        if incompatible > 0 {
                            risks += 1;
                            issues.push(json!({
                                "code":"possible_incompatible_callers",
                                "file":file["file"],
                                "name":s["name"],
                                "line":s["line"],
                                "detail":format!("{incompatible} possible incompatible call site(s); review callers."),
                            }));
                        }
                        if untested {
                            uncovered += 1;
                            issues.push(json!({
                                "code":"untested_interface_change",
                                "file":file["file"],
                                "name":s["name"],
                                "line":s["line"],
                                "detail":"A signature/removed change has no related test in the local graph.",
                            }));
                        }
                    }
                }
                if risks > 0 {
                    row["risk_symbols"] = json!(risks);
                }
                if uncovered > 0 {
                    row["untested_interface_changes"] = json!(uncovered);
                }
                if changed.len() < 12 {
                    changed.push(row);
                }
            }
        }
        Ok(_) => {
            issues.push(json!({"code":"diff_unavailable","detail":"Unexpected diff response."}))
        }
        Err(e) => issues.push(json!({"code":"diff_unavailable","detail":e})),
    }
    let deps = target["depends"].as_array();
    if let Some(deps) = deps {
        for id in deps {
            if let Some(t) = tasks.iter().find(|t| t["id"] == *id)
                && !matches!(t["state"].as_str(), Some("done"))
            {
                issues.push(json!({
                    "code":"unmet_dependency",
                    "task":id,
                    "detail":format!("Dependency is {}.", t["state"].as_str().unwrap_or("unknown")),
                }));
            }
        }
    }
    if target["state"] == "ready" {
        issues.push(json!({"code":"not_started","detail":"Start the task before treating its result as verified."}));
    }
    if target["state"] == "blocked" {
        issues.push(json!({"code":"task_blocked","detail":"The task is blocked. Resolve its recorded blocker first."}));
    }
    if target["missing"] == true {
        issues.push(json!({
            "code":"missing_card",
            "detail":"The local team card was evicted; its result cannot be verified. Reopen the requirement as a new task if needed.",
        }));
    }
    let issue_total = issues.len();
    let changed_truncated = changed_total > changed.len();
    issues.truncate(24);
    let mut out = json!({
        "workflow": wf.id,
        "task": target["id"],
        "title": target["title"],
        "role": task_role(target),
        "state": target["state"],
        "revision": target["revision"],
        "ok": issue_total == 0,
        "issues": issues,
        "issues_total": issue_total,
        "changed": changed,
        "changed_files_total": changed_total,
        "tests_executed": false,
        "hint": "These are deterministic local checks; they do not execute project tests. Run relevant tests separately, inspect findings against source, and record actual evidence with atlas_report.",
    });
    if issue_total > 0 {
        out["issue_count"] = json!(issue_total);
    }
    if issue_total > 24 {
        out["issues_truncated"] = json!(true);
    }
    if changed_truncated {
        out["changed_truncated"] = json!(true);
    }
    Ok(reply(app, out, budget(a)))
}

pub(crate) fn command(app: &mut App, name: &str, a: &Value) -> Result<Reply, String> {
    match name {
        "atlas_orchestrate" => start(app, a),
        "atlas_next" => next(app, a, false),
        "atlas_report" => report(app, a),
        "atlas_verify" => verify(app, a),
        "atlas_resume" => next(app, a, true),
        _ => Err("Unknown orchestration tool".into()),
    }
}

pub(crate) fn snapshot(root: &str) -> Value {
    let workflows = read(root).unwrap_or_default();
    let tasks = team::values(root).unwrap_or_default();
    let mut rows = vec![];
    for wf in workflows.iter().rev().take(8) {
        let cards: Vec<&Value> = wf
            .tasks
            .iter()
            .filter_map(|id| tasks.iter().find(|t| t["id"] == id.as_str()))
            .collect();
        let total = wf.tasks.len();
        let missing = total - cards.len();
        let done = cards
            .iter()
            .filter(|t| matches!(t["state"].as_str(), Some("done" | "cancelled")))
            .count()
            + missing;
        let running = cards.iter().any(|t| t["state"] == "running");
        let blocked = cards
            .iter()
            .any(|t| matches!(t["state"].as_str(), Some("blocked" | "waiting")));
        let state = if total > 0 && done == total {
            "done"
        } else if running {
            "running"
        } else if blocked {
            "blocked"
        } else {
            "ready"
        };
        let updated = cards
            .iter()
            .filter_map(|t| t["updated"].as_u64())
            .max()
            .unwrap_or(0)
            .max(wf.updated);
        let mut row = json!({
            "id":wf.id,
            "title":wf.title,
            "size":wf.size,
            "state":state,
            "tasks":total,
            "done":done,
            "updated":updated,
        });
        if missing > 0 {
            row["missing"] = json!(missing);
        }
        rows.push(row);
    }
    json!(rows)
}

pub(crate) fn is_tool(name: &str) -> bool {
    matches!(
        name,
        "atlas_orchestrate" | "atlas_next" | "atlas_report" | "atlas_verify" | "atlas_resume"
    )
}

pub(crate) fn tools() -> Vec<Value> {
    vec![
        json!({
            "name":"atlas_orchestrate",
            "description":"Start one shared Atlas workflow: create a task card (or an optional dependency plan), prepare local context and return the next step. Reuses an active workflow with the same explicit requirement. Store no secrets in task or plan text.",
            "annotations":{"readOnlyHint":false},
            "inputSchema":{"type":"object","required":["root","task"],"properties":{
                "root":{"type":"string"},
                "task":{"type":"string","description":"Explicit requirement. Persisted in the project's orchestration memory; do not include secrets."},
                "title":{"type":"string","maxLength":160,"description":"Short sanitized title."},
                "acceptance":{"type":"string","maxLength":360},
                "size":{"type":"string","enum":["small","normal","large"]},
                "mode":{"type":"string","enum":["auto","plan"],"description":"Use plan when explicit subtasks are needed."},
                "card":{"type":"string","description":"Attach an existing routed team_task ID instead of creating a new card."},
                "plan":{"type":"array","maxItems":12,"items":{"type":"object","required":["title"],"properties":{
                    "key":{"type":"string","maxLength":32},"title":{"type":"string","maxLength":160},
                    "acceptance":{"type":"string","maxLength":360},"size":{"type":"string","enum":["small","normal","large"]},
                    "depends":{"type":"array","items":{"type":"string"},"maxItems":12}
                }}},
                "force":{"type":"boolean","description":"Create another workflow even if an active one has the same requirement."},
                "budget":{"type":"integer","minimum":512,"maximum":6000}
            }}
        }),
        json!({
            "name":"atlas_next",
            "description":"Return the current task, its role/revision and a budgeted context pack for the active Atlas workflow. Read-only.",
            "annotations":{"readOnlyHint":true},
            "inputSchema":{"type":"object","required":["root"],"properties":{
                "root":{"type":"string"},"workflow":{"type":"string","description":"Optional workflow ID; otherwise the latest active workflow."},
                "budget":{"type":"integer","minimum":512,"maximum":6000}
            }}
        }),
        json!({
            "name":"atlas_report",
            "description":"Start or finish a workflow task, record concrete evidence and return the next step. action is start, pass, block, rework or cancel. revision must match. For QA/reviewer, run atlas_verify and the relevant tests first. Do not report a test you did not run.",
            "annotations":{"readOnlyHint":false},
            "inputSchema":{"type":"object","required":["root","task","action","revision"],"properties":{
                "root":{"type":"string"},"workflow":{"type":"string"},"task":{"type":"string"},
                "action":{"type":"string","enum":["start","pass","block","rework","cancel"]},
                "revision":{"type":"integer"},"owner":{"type":"string","maxLength":60},
                "evidence":{"type":"string","maxLength":480},
                "title":{"type":"string","maxLength":160},
                "acceptance":{"type":"string","maxLength":360},
                "model":{"type":"string","maxLength":60,"description":"Optional model label stored with this report for local comparison."},
                "budget":{"type":"integer","minimum":512,"maximum":6000}
            }}
        }),
        json!({
            "name":"atlas_verify",
            "description":"Run deterministic local checks for a workflow task: tracked diff, likely incompatible call sites, interface changes without related tests, unclosed dependencies and analysis gaps. Never executes project code or tests.",
            "annotations":{"readOnlyHint":true},
            "inputSchema":{"type":"object","required":["root"],"properties":{
                "root":{"type":"string"},"workflow":{"type":"string"},"task":{"type":"string"},
                "budget":{"type":"integer","minimum":512,"maximum":6000}
            }}
        }),
        json!({
            "name":"atlas_resume",
            "description":"Resume shared work after a model switch or interruption. Returns the stored requirement, whole plan, card states, recent evidence, optional per-model report counts and fresh context for the next step.",
            "annotations":{"readOnlyHint":true},
            "inputSchema":{"type":"object","required":["root"],"properties":{
                "root":{"type":"string"},"workflow":{"type":"string"},
                "budget":{"type":"integer","minimum":512,"maximum":6000}
            }}
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str, depends: &[&str]) -> PlanItem {
        PlanItem {
            key: key.into(),
            title: key.into(),
            acceptance: "fixture".into(),
            size: "small".into(),
            depends: depends.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn plan_order_resolves_dependencies() {
        let items = vec![
            item("ui", &["api"]),
            item("api", &["schema"]),
            item("schema", &[]),
        ];
        let order = order_plan(&items).unwrap();
        assert_eq!(order, vec![2, 1, 0]);
    }

    #[test]
    fn plan_rejects_cycles_and_unknown_dependencies() {
        assert!(order_plan(&[item("a", &["b"]), item("b", &["a"])]).is_err());
        assert!(order_plan(&[item("a", &["missing"])]).is_err());
    }

    #[test]
    fn plan_keys_are_unique_and_validated() {
        let a = json!({"plan":[
            {"key":"same","title":"A"},
            {"key":"same","title":"B"}
        ]});
        assert!(parse_plan(&a, "r", "t", "a", "small").is_err());
        let b = json!({"plan":[{"title":"A","depends":["t1"]}]});
        assert!(parse_plan(&b, "r", "t", "a", "small").is_err());
    }

    #[test]
    fn generated_plan_key_does_not_collide() {
        let a = json!({"plan":[
            {"key":"t2","title":"A"},
            {"title":"B"}
        ]});
        let plan = parse_plan(&a, "r", "t", "a", "small").unwrap();
        assert_ne!(plan[0].key, plan[1].key);
    }

    #[test]
    fn small_budget_keeps_machine_readable_shape() {
        let model = std::env::var("HOME")
            .map(std::path::PathBuf::from)
            .ok()
            .map(|home| home.join(".local/share/atlas/models/deepseek.json"));
        let Some(model) = model.filter(|path| path.is_file()) else {
            return;
        };
        let tok = tokenizers::Tokenizer::from_file(model).unwrap();
        let mut v = json!({
            "workflow":"0123456789abcdef",
            "requirement":"x".repeat(10000),
            "plan": (0..12).map(|i| json!({"task":format!("t{i}"),"title":"Long task title","state":"ready","role":"developer","owner":"","revision":1,"depends":[]})).collect::<Vec<_>>(),
            "step":{"task":"t0","title":"Long task title","acceptance":"a".repeat(360),"state":"ready","role":"developer","owner":"","revision":1,"last_report":{"evidence":"e".repeat(480)}},
            "action":"start",
            "next":"Start this task with atlas_report.",
            "goal":"Goal",
            "size":"normal",
            "state":"active",
            "source":"fn x() {}".repeat(500)
        });
        let text = limit(&tok, v.clone(), 512);
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert!(parsed.is_object());
        assert!(count(&tok, &text) <= 512, "{}", count(&tok, &text));
        assert_eq!(parsed["workflow"], "0123456789abcdef");
        assert_eq!(parsed["action"], "start");
        assert_eq!(parsed["step"]["task"], "t0");
        assert_eq!(parsed["step"]["revision"], 1);
        assert!(parsed.get("next").is_some() || parsed.get("hint").is_some());
        assert_eq!(parsed["truncated"], true);

        let original = "Short requirement that fits";
        v["requirement"] = json!(original);
        v["plan"] = json!([]);
        v["source"] = json!("");
        v["step"]["acceptance"] = json!("Short acceptance");
        v["step"]["last_report"] = json!({});
        let text = limit(&tok, v, 2200);
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["requirement"], original);
    }
}
