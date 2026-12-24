// One writer: Atlas's graph thread. Persist only explicit task reports.
// Runtime events stay in RAM and never include tool arguments or prompts.
use crate::{context, control, index, query::App};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Default)]
pub(crate) struct Team {
    recent: VecDeque<(String, Value)>,
}
pub(crate) fn enabled() -> bool {
    control::enabled() && control::settings()["team"] != false
}
fn short(s: &str, n: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(n)
        .collect()
}
fn file(root: &str) -> String {
    format!("data/{}/team.json", index::hash(root))
}
#[derive(Serialize, Deserialize, Clone)]
struct Task {
    id: String,
    title: String,
    acceptance: String,
    owner: String,
    stages: Vec<String>,
    stage: usize,
    state: String,
    revision: u64,
    updated: u64,
    reports: Vec<Value>,
    depends: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    request: Option<String>,
}
fn read(root: &str) -> Result<Vec<Task>, String> {
    match std::fs::read(file(root)) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.to_string()),
    }
}
pub(crate) fn values(root: &str) -> Result<Vec<Value>, String> {
    read(root)?
        .into_iter()
        .map(|task| serde_json::to_value(task).map_err(|e| e.to_string()))
        .collect()
}
fn required(a: &Value, key: &str, n: usize) -> Result<String, String> {
    let s = a[key].as_str().unwrap_or("").trim();
    if s.is_empty() || s.chars().count() > n {
        return Err(format!("Expected {key} (1–{n} characters)"));
    }
    Ok(short(s, n))
}
impl Task {
    fn summary(&self) -> Value {
        json!({"task":self.id,"title":self.title,"state":self.state,"role":self.stages.get(self.stage),
            "owner":self.owner,"revision":self.revision,"updated":self.updated,"depends":self.depends})
    }
}
fn update(tasks: &mut Vec<Task>, a: &Value) -> Result<Value, String> {
    let op = a["action"].as_str().unwrap_or("");
    if op == "create" {
        let stages = match a["size"].as_str().unwrap_or("normal") {
            "small" => vec!["developer", "qa"],
            "normal" => vec!["architect", "developer", "qa", "reviewer"],
            "large" => vec!["analyst", "architect", "developer", "qa", "reviewer"],
            _ => return Err("Unknown size".into()),
        };
        let depends: Vec<String> = match a.get("depends") {
            None => vec![],
            Some(v) => serde_json::from_value(v.clone()).map_err(|_| "Invalid dependencies")?,
        };
        if depends.len() > 12 || depends.iter().any(|id| !tasks.iter().any(|t| t.id == *id)) {
            return Err("Unknown dependency or more than 12 dependencies".into());
        }
        if tasks.len() >= 100 {
            let i = tasks
                .iter()
                .position(|t| {
                    matches!(t.state.as_str(), "done" | "cancelled")
                        && !depends.contains(&t.id)
                        && !tasks.iter().any(|d| d.depends.contains(&t.id))
                })
                .ok_or("Task limit reached")?;
            tasks.remove(i);
        }
        let mut bytes = [0u8; 8];
        getrandom::fill(&mut bytes).map_err(|_| "Random ID unavailable")?;
        let id = format!("{:016x}", u64::from_le_bytes(bytes));
        let waiting = tasks
            .iter()
            .any(|t| depends.contains(&t.id) && t.state != "done");
        let task = Task {
            id,
            title: required(a, "title", 160)?,
            acceptance: required(a, "acceptance", 360)?,
            owner: String::new(),
            stages: stages.into_iter().map(str::to_owned).collect(),
            stage: 0,
            revision: 1,
            updated: now(),
            reports: vec![],
            depends,
            request: None,
            state: if waiting { "waiting" } else { "ready" }.into(),
        };
        let result = task.summary();
        tasks.push(task);
        return Ok(result);
    }
    let id = required(a, "task", 16)?;
    let t = tasks
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or("Unknown task")?;
    if a["revision"].as_u64() != Some(t.revision) {
        return Err("Task changed. Read the current revision.".into());
    }
    let role = t.stages.get(t.stage).ok_or("Already finished")?.clone();
    if matches!(t.state.as_str(), "cancelled" | "done") {
        return Err("Already closed".into());
    }
    match op {
        "start" if matches!(t.state.as_str(), "ready" | "blocked") => {
            // A first start may replace generated title/acceptance with a
            // concrete specification. Routed cards already carry a request;
            // workflow cards leave it empty until this first clarification.
            if t.stage == 0 && (t.request.is_some() || t.reports.is_empty()) {
                if a.get("title").is_some() {
                    t.title = required(a, "title", 160)?;
                }
                if a.get("acceptance").is_some() {
                    t.acceptance = required(a, "acceptance", 360)?;
                }
            }
            t.owner = required(a, "owner", 60)?;
            t.state = "running".into()
        }
        "pass" | "block" | "rework" | "cancel" if op == "cancel" || t.state == "running" => {
            let evidence = required(a, "evidence", 480)?;
            if op != "cancel" && a["owner"] != t.owner {
                return Err("Wrong assignee".into());
            }
            if op == "rework" && !matches!(role.as_str(), "qa" | "reviewer") {
                return Err("Only QA or review can request rework".into());
            }
            let mut report =
                json!({"role":role,"owner":t.owner,"action":op,"evidence":evidence,"at":now()});
            if let Some(model) = a["model"].as_str().filter(|m| {
                !m.trim().is_empty()
                    && m.chars().count() <= 60
                    && m.chars().all(|c| c.is_ascii_alphanumeric() || "-_.:/@ ".contains(c))
            }) {
                report["model"] = json!(model.trim());
            }
            t.reports.push(report);
            if t.reports.len() > 20 {
                t.reports.remove(0);
            }
            match op {
                "cancel" => t.state = "cancelled".into(),
                "block" => t.state = "blocked".into(),
                "rework" => {
                    t.stage = t
                        .stages
                        .iter()
                        .position(|r| r == "developer")
                        .ok_or("Missing developer")?;
                    t.state = "ready".into()
                }
                _ => {
                    t.stage += 1;
                    t.state = if t.stage == t.stages.len() {
                        "done"
                    } else {
                        "ready"
                    }
                    .into()
                }
            }
            t.owner.clear();
        }
        _ => {
            return Err("Invalid transition. Start a ready stage before reporting results.".into());
        }
    }
    t.revision += 1;
    t.updated = now();
    let result = t.summary();
    if t.state == "done" {
        let done: Vec<_> = tasks
            .iter()
            .filter(|t| t.state == "done")
            .map(|t| t.id.clone())
            .collect();
        for other in tasks
            .iter_mut()
            .filter(|t| t.state == "waiting" && t.depends.iter().all(|d| done.contains(d)))
        {
            other.state = "ready".into();
            other.revision += 1;
            other.updated = now();
        }
    }
    Ok(result)
}
pub(crate) fn automatic(
    app: &mut App,
    root: &str,
    client: &str,
    size: &str,
    key: &str,
) -> Option<Value> {
    let mut tasks = read(root).ok()?;
    if let Some(existing) = tasks.iter().rev().find(|t| {
        t.request.as_deref() == Some(key) && !matches!(t.state.as_str(), "cancelled" | "done")
    }) {
        return Some(existing.summary());
    }
    let label = match size {
        "large" => "Изменение системы",
        "small" => "Исправление",
        _ => "Разработка",
    };
    let title = format!("{client} · {label} · {}", &key[..6]);
    let card=update(&mut tasks,&json!({"action":"create","size":size,"title":title,"acceptance":"Уточнить критерии по запросу и проверить результат"})).ok()?;
    tasks.last_mut()?.request = Some(key.to_owned());
    index::atomic(Path::new(&file(root)), &serde_json::to_vec(&tasks).ok()?).ok()?;
    app.team
        .push(root, client, "", &format!("auto · {title}"), "completed");
    Some(card)
}
pub(crate) fn command(app: &mut App, a: &Value) -> Result<Value, String> {
    let root = a["root"]
        .as_str()
        .filter(|r| app.graphs.contains_key(*r))
        .ok_or("Unknown project")?;
    if !enabled() {
        return Err("Team disabled".into());
    }
    let mut tasks = read(root)?;
    if a["action"] == "list" {
        if let Some(id) = a["task"].as_str() {
            return Ok(json!(
                tasks.iter().find(|t| t.id == id).ok_or("Unknown task")?
            ));
        }
        return Ok(json!(
            tasks
                .iter()
                .rev()
                .filter(|t| !matches!(t.state.as_str(), "done" | "cancelled"))
                .map(Task::summary)
                .collect::<Vec<_>>()
        ));
    }
    let result = update(&mut tasks, a)?;
    index::atomic(
        Path::new(&file(root)),
        &serde_json::to_vec(&tasks).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let actor = a["owner"].as_str().unwrap_or("Atlas");
    let action = format!(
        "{} · {}",
        a["action"].as_str().unwrap_or(""),
        result["title"].as_str().unwrap_or("")
    );
    app.team.push(
        root,
        actor,
        "",
        &action,
        match a["action"].as_str() {
            Some("block") => "blocked",
            Some("cancel") => "aborted",
            Some("rework") => "failed",
            _ => "completed",
        },
    );
    Ok(result)
}
impl Team {
    pub fn push(&mut self, root: &str, actor: &str, parent: &str, action: &str, state: &str) {
        if self.recent.len() >= 256 {
            self.recent.pop_front();
        }
        self.recent.push_back((root.into(),json!({"actor":short(actor,48),"parent":short(parent,40),"action":short(action,100),"state":state,"at":now()})));
    }
}
pub(crate) fn brief(app: &App, p: &Value) -> Option<Value> {
    let root = context::project(p["cwd"].as_str()?)?;
    if !enabled() || !app.graphs.contains_key(&root) {
        return None;
    }
    let task = read(&root).ok()?.into_iter().find(|t| {
        p["task"] == t.id
            && p["revision"] == t.revision
            && t.state == "running"
            && t.owner == "Atlas"
    })?;
    let role = task.stages.get(task.stage)?;
    if !matches!(role.as_str(), "analyst" | "architect" | "reviewer") {
        return None;
    }
    Some(json!({"task":task.id,"role":role,"title":task.title,"acceptance":task.acceptance}))
}
pub(crate) fn event(app: &mut App, p: &Value) -> Option<()> {
    let root = context::project(p["cwd"].as_str()?)?;
    if !app.graphs.contains_key(&root) || !enabled() {
        return None;
    }
    let state = p["state"].as_str()?;
    if !matches!(
        state,
        "running" | "completed" | "failed" | "blocked" | "aborted" | "waiting"
    ) {
        return None;
    }
    app.team.push(
        &root,
        p["actor"].as_str()?,
        p["parent"].as_str().unwrap_or(""),
        p["action"].as_str()?,
        state,
    );
    Some(())
}
pub(crate) fn snapshot(app: &App, root: &str) -> Value {
    if !app.graphs.contains_key(root) {
        return json!({"error":"Unknown project"});
    }
    let tasks = match read(root) {
        Ok(t) => t,
        Err(e) => return json!({"error":e}),
    };
    let recent: Vec<_> = app
        .team
        .recent
        .iter()
        .rev()
        .filter(|(r, _)| r == root)
        .take(100)
        .map(|(_, v)| v)
        .collect();
    json!({"enabled":enabled(),"now":now(),"tasks":tasks,"events":recent,
        "workflows":crate::orchestration::snapshot(root)})
}

#[cfg(test)]
mod tests {
    use super::*;
    fn create(tasks: &mut Vec<Task>, depends: Value) -> Value {
        update(tasks,&json!({"action":"create","title":"Fix parser","acceptance":"Fixture passes","size":"small","depends":depends})).unwrap()
    }
    fn step(tasks: &mut Vec<Task>, t: &Value, op: &str) -> Result<Value, String> {
        update(
            tasks,
            &json!({"action":op,"task":t["task"],"revision":t["revision"],"owner":"A","evidence":"fixture"}),
        )
    }
    #[test]
    fn revisions_rework_and_dependencies() {
        let mut tasks = vec![];
        let first = create(&mut tasks, json!([]));
        let waiting = create(&mut tasks, json!([first["task"]]));
        assert!(step(&mut tasks, &waiting, "start").is_err());
        let mut t = step(&mut tasks, &first, "start").unwrap();
        assert!(step(&mut tasks, &first, "pass").is_err());
        assert!(step(&mut tasks, &t, "rework").is_err());
        assert!(
            update(
                &mut tasks,
                &json!({"action":"pass","task":t["task"],"owner":"A","revision":2})
            )
            .is_err()
        );
        for op in [
            "pass", "start", "rework", "start", "pass", "start", "block", "start", "pass",
        ] {
            t = step(&mut tasks, &t, op).unwrap();
        }
        assert_eq!(t["state"], "done");
        assert_eq!(tasks[1].state, "ready");
        let restored: Vec<Task> =
            serde_json::from_slice(&serde_json::to_vec(&tasks).unwrap()).unwrap();
        assert_eq!(restored[0].reports.len(), 5);
        assert!(step(&mut tasks, &t, "start").is_err());
    }
    #[test]
    fn cancelled_work_never_unblocks_dependents() {
        let mut tasks = vec![];
        let a = create(&mut tasks, json!([]));
        create(&mut tasks, json!([a["task"]]));
        step(&mut tasks, &a, "cancel").unwrap();
        assert_eq!(tasks[1].state, "waiting");
        assert!(
            update(
                &mut tasks,
                &json!({"action":"create","depends":["unknown"]})
            )
            .is_err()
        );
    }
}
