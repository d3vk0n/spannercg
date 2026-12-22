use crate::{index::*, model::*};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::Path,
    process::Command,
};
use tokenizers::Tokenizer;
pub struct App {
    pub metrics: Value,
    pub metrics_dirty: bool,
    pub graphs: BTreeMap<String, Graph>,
    pub model: Model,
    pub tok: Tokenizer,
}
pub fn memory(root: &str) -> std::path::PathBuf {
    format!("data/{}/architecture.md", hash(root)).into()
}
fn source(root: &str, n: &Value) -> String {
    let Some(path) = Path::new(root)
        .join(n["file"].as_str().unwrap_or(""))
        .canonicalize()
        .ok()
        .filter(|p| {
            p.starts_with(root) && p.is_file() && p.metadata().is_ok_and(|m| m.len() <= 4194304)
        })
    else {
        return String::new();
    };
    let start = n["line"].as_u64().unwrap_or(1).saturating_sub(1);
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .skip(start as usize)
        .take((n["end"].as_u64().unwrap_or(0).saturating_sub(start) as usize).min(300))
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(24000)
        .collect()
}
impl App {
    pub fn next_embedding(&mut self) -> bool {
        for (root, g) in &mut self.graphs {
            if let Some((path, f)) = g.files.iter_mut().find(|(_, f)| f.vector.is_empty()) {
                let passage = |code: bool| {
                    format!(
                        "passage: {} {}",
                        path,
                        f.symbols
                            .iter()
                            .skip(1)
                            .take(32)
                            .map(|s| if code && !s.signature.is_empty() {
                                s.signature.as_str()
                            } else {
                                s.name.as_str()
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    )
                };
                match self.model.encode(&passage(false), &passage(true)) {
                    Ok(v) => {
                        f.vector = v;
                        f.encoder = self.model.name.clone();
                        if let Err(e) = save(root, path, f) {
                            eprintln!("save vector {e}")
                        }
                    }
                    Err(e) => {
                        eprintln!("embed {e}");
                        return false;
                    }
                }
                return true;
            }
        }
        false
    }
    pub fn query(&mut self, a: &Value, tool: &str) -> Result<Value, String> {
        let roots: Vec<_> = self.graphs.keys().collect();
        if tool == "request_project" {
            return crate::control::pending(a["root"].as_str().unwrap_or(""));
        }
        if tool == "projects" {
            return Ok(json!(roots));
        }
        if tool == "count_tokens" {
            return Ok(
                json!({"tokens":count(&self.tok,a["text"].as_str().unwrap_or("")),"tokenizer":"DeepSeek-V3.2"}),
            );
        }
        let root = a["root"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| {
                if tool == "dashboard" {
                    roots.first().map(|r| r.as_str())
                } else {
                    None
                }
            })
            .ok_or("Select root")?;
        let g = self.graphs.get(root).ok_or("Unknown project")?;
        let refs_only = tool == "get_task_context" && a["references_only"] == true;
        let notes = if refs_only {
            String::new()
        } else {
            match fs::read_to_string(memory(root)) {
                Ok(t) => t,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(e.to_string()),
            }
        };
        if tool == "remember_decision" {
            let t = a["text"].as_str().unwrap_or("").trim();
            if t.is_empty() || t.len() > 8000 || notes.len() > 64000 {
                return Err("Invalid decision length or memory full".into());
            }
            atomic(&memory(root), format!("{notes}- {t}\n").as_bytes())
                .map_err(|e| e.to_string())?;
            return Ok(json!("Saved"));
        }
        let mut cross = vec![];
        if !refs_only
            && matches!(
                tool,
                "api_links" | "get_architecture" | "get_task_context" | "dashboard"
            )
        {
            for (file, f) in &g.files {
                for (path, server) in &f.routes {
                    for (other, h) in &self.graphs {
                        if other == root {
                            continue;
                        }
                        for (dest, df) in &h.files {
                            if df.routes.iter().any(|(p, s)| p == path && s != server) {
                                cross.push(json!({"route":path,"file":file,"role":if path.starts_with("event:"){if *server{"subscriber"}else{"publisher"}}else if *server{"server"}else{"client"},"peer":other,"peer_file":dest,"confidence":"path heuristic"}))
                            }
                        }
                    }
                }
            }
        }
        if tool == "api_links" {
            return Ok(json!(cross));
        }
        if tool == "review_changes" {
            let out = Command::new("git")
                .args(["diff", "--name-only", "-z", "HEAD", "--"])
                .current_dir(root)
                .output()
                .map_err(|e| e.to_string())?;
            if !out.status.success() {
                return Err("git diff failed".into());
            }
            let mut review = vec![];
            for path in String::from_utf8_lossy(&out.stdout)
                .split('\0')
                .filter(|s| !s.is_empty())
            {
                let mut impact = HashSet::new();
                for &id in g.ids.get(path).into_iter().flatten() {
                    for (b, _, _) in g.adjacent(id, "impact") {
                        let p = g.nodes[&b]["file"].as_str().unwrap();
                        if p != path {
                            impact.insert(p);
                        }
                    }
                }
                review.push(json!({"file":path,"potential_dependents":impact}))
            }
            return Ok(json!(review));
        }
        let q = a["q"].as_str().unwrap_or("").to_lowercase();
        let terms: Vec<_> = q.split_whitespace().take(20).collect();
        let semantic =
            tool == "semantic_search" || tool == "get_task_context" || a["semantic"] == true;
        let mut scores = HashMap::new();
        if semantic && !q.is_empty() {
            let query = format!("query: {q}");
            let v = self
                .model
                .encode(&query, &query)
                .map_err(|e| e.to_string())?;
            let mut candidates = vec![];
            for (p, f) in &g.files {
                if f.encoder != self.model.name || f.vector.len() != v.len() {
                    continue;
                }
                let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
                if self.model.name == crate::catalog::HYBRID {
                    let mid = v.len() / 2;
                    candidates.push((
                        p.as_str(),
                        [
                            dot(&v[..mid], &f.vector[..mid]),
                            dot(&v[mid..], &f.vector[mid..]),
                        ],
                    ));
                } else {
                    scores.insert(p.as_str(), dot(&v, &f.vector));
                }
            }
            if !candidates.is_empty() {
                scores = fuse(
                    candidates,
                    q.chars().any(|c| ('а'..='я').contains(&c) || c == 'ё'),
                );
            }
        }
        let mut rank = vec![];
        let files_only = tool == "semantic_search" || a["semantic"] == true;
        for (path, entry) in &g.files {
            let file = path.to_lowercase();
            let semantic_score = scores.get(path.as_str()).map_or(0, |v| (v * 1000.) as i32);
            let file_terms: Vec<_> = terms.iter().map(|t| file.contains(t)).collect();
            for (&id, symbol) in g.ids[path].iter().zip(&entry.symbols) {
                if files_only && symbol.kind != "file" {
                    continue;
                }
                let name = &symbol.name;
                let key = name.to_lowercase();
                let mut score = if q.is_empty() {
                    1
                } else if key == q {
                    5000
                } else if key.starts_with(&q) {
                    2000
                } else {
                    terms
                        .iter()
                        .zip(&file_terms)
                        .map(|(t, in_file)| {
                            if key.contains(t) {
                                250
                            } else if *in_file {
                                80
                            } else {
                                0
                            }
                        })
                        .sum::<i32>()
                };
                score += semantic_score;
                if semantic && symbol.kind == "file" {
                    score += 15;
                }
                if score > 0 {
                    rank.push((score, g.callers.get(name).map_or(0, |s| s.len()), id))
                }
            }
        }
        // Only the best 30 hits are visible or used for alternative files.
        if rank.len() > 30 {
            rank.select_nth_unstable_by(30, |a, b| b.cmp(a));
            rank.truncate(30);
        }
        rank.sort_unstable_by(|a, b| b.cmp(a));
        let hits: Vec<_> = rank.iter().take(30).map(|x| &g.nodes[&x.2]).collect();
        if matches!(tool, "search_code" | "semantic_search") {
            return Ok(json!(hits));
        }
        if refs_only {
            let Some(id) = a["id"].as_u64().or_else(|| rank.first().map(|x| x.2)) else {
                return Ok(json!({"hits":[]}));
            };
            let n = g.nodes.get(&id).ok_or("Symbol no longer exists")?;
            let reference = |n: &Value| json!({"id":n["id"],"name":n["name"],"file":n["file"],"line":n["line"]});
            let mut files = HashSet::from([n["file"].as_str().unwrap()]);
            let alternatives: Vec<_> = hits
                .into_iter()
                .filter(|x| files.insert(x["file"].as_str().unwrap()))
                .take(4)
                .map(reference)
                .collect();
            return Ok(json!({"primary":reference(n),"alternatives":alternatives}));
        }
        let edges: usize = g
            .callers
            .iter()
            .filter(|(k, _)| g.names.get(*k).is_some_and(|s| !s.is_empty()))
            .map(|(_, v)| v.len())
            .sum::<usize>()
            + g.nodes.len()
            - g.files.len();
        let mut d = json!({"root":root,"projects":roots,"files":g.files.len(),"nodes":g.nodes.len(),"edges":edges,"restored":g.restored,"skipped":g.skipped,"embedded":g.files.values().filter(|f|!f.vector.is_empty()).count(),"hits":hits,"memory":notes,"api_links":cross});
        if tool == "get_architecture" {
            return Ok(d);
        }
        let Some(id) = a["id"].as_u64().or_else(|| rank.first().map(|x| x.2)) else {
            return Ok(d);
        };
        let n = g.nodes.get(&id).ok_or("Symbol no longer exists")?;
        let mode = match tool {
            "get_impact" | "find_tests" => "impact",
            "trace_flow" => "flow",
            _ => a["mode"].as_str().unwrap_or(""),
        };
        let mut seen = HashSet::from([id]);
        let mut frontier = vec![id];
        let mut rel = vec![];
        'walk: for depth in 1..=a["depth"]
            .as_u64()
            .unwrap_or(if mode.is_empty() { 1 } else { 3 })
            .clamp(1, 5)
        {
            let mut next = vec![];
            for parent in frontier {
                for (b, out, k) in g.adjacent(parent, mode) {
                    if seen.insert(b) {
                        next.push(b);
                        rel.push(json!({"via":parent,"out":out,"type":k,"depth":depth,"node":g.nodes[&b]}));
                        if rel.len() == 150 {
                            d["truncated"] = json!(true);
                            break 'walk;
                        }
                    }
                }
            }
            frontier = next;
        }
        if tool == "find_tests" {
            rel.retain(|l| {
                let p = l["node"]["file"].as_str().unwrap().to_lowercase();
                p.contains("test") || p.contains("spec")
            })
        }
        if tool == "get_task_context" {
            let mut files = HashSet::from([n["file"].as_str().unwrap()]);
            let mut alternatives = vec![];
            for x in hits.iter().filter(|x| **x != n) {
                if files.insert(x["file"].as_str().unwrap()) {
                    alternatives.push(x);
                    if alternatives.len() == 5 {
                        break;
                    }
                }
            }
            let related: Vec<_> = cross.iter().filter(|c| c["file"] == n["file"]).collect();
            return Ok(
                json!({"primary":n,"alternatives":alternatives,"dependencies":rel.iter().take(8).collect::<Vec<_>>(),"architecture":fit(&self.tok,&notes,400),"api_links":related,"source":source(root,n)}),
            );
        }
        if tool == "get_symbol" {
            return Ok(json!({"symbol":n,"source":source(root,n)}));
        }
        if tool != "dashboard" {
            return Ok(json!({"symbol":n,"links":rel,"truncated":d["truncated"]}));
        }
        d["symbol"] = n.clone();
        d["links"] = json!(rel);
        d["source"] = json!(source(root, n));
        Ok(d)
    }
}

// Reciprocal rank fusion keeps both encoders on comparable scales.
fn fuse(mut candidates: Vec<(&str, [f32; 2])>, russian: bool) -> HashMap<&str, f32> {
    let weights = if russian { [0.75, 0.25] } else { [0.45, 0.55] };
    let mut scores = HashMap::new();
    for (i, w) in weights.into_iter().enumerate() {
        candidates.sort_unstable_by(|a, b| b.1[i].total_cmp(&a.1[i]).then(a.0.cmp(b.0)));
        for (rank, (path, _)) in candidates.iter().enumerate() {
            *scores.entry(*path).or_insert(0.) += w * 61. / (61. + rank as f32);
        }
    }
    scores
}
#[test]
fn language_weighting() {
    let rows = vec![("names", [0.9, 0.3]), ("code", [0.4, 0.8])];
    let ru = fuse(rows.clone(), true);
    let en = fuse(rows, false);
    assert!(ru["names"] > ru["code"]);
    assert!(en["code"] > en["names"]);
}
