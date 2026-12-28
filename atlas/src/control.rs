use crate::{
    index::{Graph, atomic},
    model::Model,
    query::App,
};
use notify::Watcher;
use serde_json::{Value, json};
use std::{collections::HashSet, fs, path::Path};
use sysinfo::{ProcessesToUpdate, System};
pub fn read(p: &str) -> Value {
    fs::read(p)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or(json!({}))
}
pub fn write(p: &str, v: &Value) -> Result<(), String> {
    atomic(Path::new(p), v.to_string().as_bytes()).map_err(|e| e.to_string())
}
pub fn validate(root: &str) -> Result<String, String> {
    if !Path::new(root).is_absolute() || root.contains(['\n', '\r']) {
        return Err("Укажите полный путь к репозиторию".into());
    }
    let p = Path::new(root).canonicalize().map_err(|e| e.to_string())?;
    if !p.join(".git").exists() {
        return Err("Не найден .git в корне проекта".into());
    }
    fs::read_dir(&p).map_err(|e| e.to_string())?;
    Ok(p.to_string_lossy().to_string())
}
pub fn pending(root: &str) -> Result<Value, String> {
    let p = validate(root)?;
    write("./pending.json", &json!({"root":p}))?;
    Ok(json!({"pending":p,"confirm":"http://127.0.0.1:17843/"}))
}
pub fn roots() -> Vec<String> {
    fs::read_to_string("projects.txt")
        .unwrap_or_default()
        .lines()
        .filter(|x| !x.is_empty())
        .map(String::from)
        .collect()
}
pub fn settings() -> Value {
    read("settings.json")
}
// One switch for every agent-facing Atlas capability. A marker file keeps the
// state readable by the service, the Harness plugin and the prompt hook
// without a shared cache that could go stale. Missing file means "on".
pub const OFF: &str = "./.disabled-atlas";
pub fn enabled() -> bool {
    !Path::new(OFF).exists()
}
pub fn status(app: &App, sys: &mut System) -> Value {
    let pid = sysinfo::get_current_pid().unwrap();
    sys.refresh_processes(ProcessesToUpdate::Some(&[pid]), true);
    let proc = sys.process(pid);
    let disk = app
        .graphs
        .values()
        .zip(app.graphs.keys())
        .map(|(g, r)| {
            g.files
                .keys()
                .filter_map(|p| fs::metadata(crate::index::shard(r, p)).ok())
                .map(|m| m.len())
                .sum::<u64>()
        })
        .sum::<u64>();
    let summaries: std::collections::BTreeMap<_, _> = app
        .graphs
        .iter()
        .map(|(root, g)| (root, g.summary()))
        .collect();
    let mut perf = crate::performance::status();
    let mut bytes = 0usize;
    let mut functions = 0usize;
    let mut pending = 0usize;
    for g in app.graphs.values() {
        pending +=
            g.pending_files.len() + g.pending_functions.values().map(Vec::len).sum::<usize>();
        for f in g.files.values() {
            bytes += 4 * f.vector.len();
            for s in &f.symbols {
                bytes += 4 * s.embedding.len();
                functions += usize::from(!s.embedding.is_empty());
            }
        }
    }
    perf["vector_bytes"] = json!(bytes);
    perf["functions"] = json!(functions);
    perf["experiment"] = app.experiment.status();
    perf["sessions"] = app.sessions.stats();
    perf["pending"] = json!(pending);
    json!({"performance":perf,"summaries":summaries,"version":env!("CARGO_PKG_VERSION"),"roots":roots(),"pending":read("pending.json")["root"],"settings":settings(),"catalog":crate::catalog::list(),"model":app.model.name,"metrics":app.metrics,"rss":proc.map(|p|p.memory()),"cpu":proc.map(|p|p.cpu_usage()),"disk":disk,"skills":crate::skills::status(),"enabled":enabled(),"agents":crate::setup::agents(),"command":std::env::current_exe().ok(),"ready":app.graphs.keys().collect::<Vec<_>>()})
}
pub fn manage(
    app: &mut App,
    w: &mut notify::RecommendedWatcher,
    a: Value,
) -> Result<Value, String> {
    let op = a["op"].as_str().unwrap_or("");
    let root = a["root"].as_str().unwrap_or("");
    let mut list = roots();
    match op {
        "reject" => write("./pending.json", &json!({}))?,
        "add" | "remove" | "sync" => {
            let r = if op == "add" {
                validate(root)?
            } else if list.iter().any(|r| r == root) {
                root.to_string()
            } else {
                return Err("Unknown root".into());
            };
            if op == "remove" {
                list.retain(|p| p != &r)
            } else if !list.contains(&r) {
                list.push(r.clone())
            }
            if op != "remove" && !Path::new(&r).is_dir() {
                return Err("Project unavailable".into());
            }
            atomic(
                Path::new("./projects.txt"),
                format!("{}\n", list.join("\n")).as_bytes(),
            )
            .map_err(|e| e.to_string())?;
            if op == "remove" {
                app.experiment.splits.clear();
                app.graphs.remove(&r);
                let _ = w.unwatch(Path::new(&r));
            } else {
                if !app.graphs.contains_key(&r) {
                    if let Err(e) = w.watch(Path::new(&r), notify::RecursiveMode::Recursive) {
                        eprintln!("watch {e}")
                    }
                }
                let mut g = Graph::default();
                g.sync(&r);
                app.graphs.insert(r.clone(), g);
                if read("pending.json")["root"] == r {
                    write("./pending.json", &json!({}))?
                }
            }
        }
        "memory" => {
            if !app.graphs.contains_key(root) {
                return Err("Unknown root".into());
            }
            let text = a["text"].as_str().ok_or("Missing text")?;
            if text.len() > 64000 {
                return Err("Limit 64 KB".into());
            }
            let p = crate::query::memory(root);
            let current = fs::read_to_string(&p).unwrap_or_default();
            if a["previous"] != current {
                return Err("Записи изменились. Обновите страницу".into());
            }
            atomic(&p, text.as_bytes()).map_err(|e| e.to_string())?
        }
        "settings" => {
            let previous = settings();
            let profile = a["profile"]
                .as_str()
                .or(previous["profile"].as_str())
                .unwrap_or("balanced");
            if !matches!(profile, "economy" | "balanced" | "quality") {
                return Err("Unknown profile".into());
            }
            let cache = a["cache_mib"]
                .as_u64()
                .or(previous["cache_mib"].as_u64())
                .unwrap_or(32)
                .min(512);
            let rate = a["rate"]
                .as_f64()
                .or(previous["rate"].as_f64())
                .unwrap_or(0.)
                .clamp(0., 1000000.);
            let exclude = a["exclude"].as_str().unwrap_or("").trim();
            let budget = a["budget"].as_u64().unwrap_or(3000).clamp(64, 32000);
            let model = a["model"].as_str().unwrap_or("e5");
            crate::catalog::parts(model)?;
            let mut next = None;
            if model != app.model.name {
                crate::setup::models(model)?;
                next = Some(Model::load(model).map_err(|e| e.to_string())?);
            }
            let max_kib = a["max_kib"]
                .as_u64()
                .or_else(|| settings()["max_kib"].as_u64())
                .unwrap_or(4096)
                .clamp(16, 4096);
            let rescan = settings()["exclude"] != exclude || settings()["max_kib"] != max_kib;
            write(
                "./settings.json",
                &json!({
                    "compact_history":a["compact_history"].as_bool().or(previous["compact_history"].as_bool()).unwrap_or(false),
                    "guard_writes":a["guard_writes"].as_bool().or(previous["guard_writes"].as_bool()).unwrap_or(false),
                    "snapshots":a["snapshots"].as_bool().or(previous["snapshots"].as_bool()).unwrap_or(false),
                    "reuse_reads":a["reuse_reads"].as_bool().or(previous["reuse_reads"].as_bool()).unwrap_or(false),
                    "team":a["team"].as_bool().or(previous["team"].as_bool()).unwrap_or(true),
                    "experimental":a["experimental"].as_bool().or(previous["experimental"].as_bool()).unwrap_or(false),
                    "profile":profile,"cache_mib":cache,"rate":rate,"max_kib":max_kib,
                    "exclude":exclude,"budget":budget,"model":model
                }),
            )?;
            app.experiment.splits.clear();
            app.experiment.priority = None;
            crate::performance::configure(cache);
            if let Some(m) = next {
                app.model = m;
            }
            for (r, g) in &mut app.graphs {
                if rescan {
                    g.sync(r);
                }
                for path in g.files.keys().cloned().collect::<Vec<_>>() {
                    if g.files[&path].encoder != model {
                        g.files.get_mut(&path).unwrap().reset_vectors();
                        g.schedule(&path);
                    }
                }
            }
        }
        "skill" => crate::skills::set(a["skill"].as_str().unwrap_or(""), a["enable"] == true)?,
        "atlas" => {
            if a["enable"] == true {
                if Path::new(OFF).exists() {
                    fs::remove_file(OFF).map_err(|e| e.to_string())?
                }
            } else {
                app.experiment.splits.clear();
                atomic(Path::new(OFF), b"disabled").map_err(|e| e.to_string())?
            }
        }
        "agent" => crate::setup::agent(a["agent"].as_str().unwrap_or(""), a["enable"] == true)?,
        "reset" => {
            crate::performance::reset();
            app.team = Default::default();
            app.experiment = Default::default();
            app.sessions = Default::default();
            app.metrics = json!({});
            write("./metrics.json", &app.metrics)?
        }
        _ => return Err("Unknown operation".into()),
    }
    Ok(json!({"ok":true}))
}
pub fn ignored() -> HashSet<String> {
    settings()["exclude"]
        .as_str()
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().into())
        .collect()
}
