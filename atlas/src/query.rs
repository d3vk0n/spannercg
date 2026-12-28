use crate::{index::*, model::*};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::Path,
};
use tokenizers::Tokenizer;
pub struct App {
    pub(crate) team: crate::team::Team,
    pub(crate) experiment: crate::experiment::Experiment,
    pub(crate) sessions: crate::session::Sessions,
    pub metrics: Value,
    pub metrics_dirty: bool,
    pub graphs: BTreeMap<String, Graph>,
    pub model: Model,
    pub tok: Tokenizer,
}
pub fn memory(root: &str) -> std::path::PathBuf {
    format!("data/{}/architecture.md", hash(root)).into()
}
pub(crate) struct StaleSymbol {
    pub path: String,
    pub name: String,
}
// Only open the indexed regular file, never a replacement symlink or an escaped path.
pub(crate) fn indexed_text(root: &str, file: &str) -> Option<String> {
    use std::io::Read;
    let path = Path::new(root).join(file);
    let canonical = path.canonicalize().ok()?;
    let meta = canonical.metadata().ok()?;
    if canonical != path || !canonical.starts_with(root) || !meta.is_file() || meta.len() > 4194304
    {
        return None;
    }
    let mut text = String::new();
    let size = fs::File::open(canonical)
        .ok()?
        .take(4194305)
        .read_to_string(&mut text)
        .ok()?;
    (size <= 4194304).then_some(text)
}

fn source(
    root: &str,
    n: &Value,
    check: Option<(&str, &mut Option<StaleSymbol>)>,
) -> Result<String, String> {
    let content = indexed_text(root, n["file"].as_str().unwrap_or(""));
    if let Some((expected, stale)) = check
        && !content
            .as_ref()
            .is_some_and(|s| expected == format!("v3:{}", hash(s)))
    {
        *stale = Some(StaleSymbol {
            path: n["file"].as_str().unwrap_or_default().into(),
            name: n["name"].as_str().unwrap_or_default().into(),
        });
        return Err("Stale source".into());
    }
    let start = n["line"].as_u64().unwrap_or(1).saturating_sub(1);
    Ok(content
        .unwrap_or_default()
        .lines()
        .skip(start as usize)
        .take((n["end"].as_u64().unwrap_or(0).saturating_sub(start) as usize).min(300))
        .collect::<Vec<_>>()
        .join("\n")
        .chars()
        .take(24000)
        .collect())
}
impl App {
    pub fn query(&mut self, a: &Value, tool: &str) -> Result<Value, String> {
        self.query_inner(a, tool, None)
    }
    pub(crate) fn query_inner(
        &mut self,
        a: &Value,
        tool: &str,
        stale: Option<&mut Option<StaleSymbol>>,
    ) -> Result<Value, String> {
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
        if tool == "review_changes" {
            return review::changes(root, g, a["q"].as_str().unwrap_or(""));
        }
        let alternatives_limit = a["_alternatives"].as_u64().unwrap_or(5).clamp(1, 10) as usize;
        let refs_only = tool == "get_task_context" && a["references_only"] == true;
        let notes = if refs_only
            || matches!(
                tool,
                "search_code" | "trace_flow" | "get_impact" | "find_tests"
            ) {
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
        let raw = a["q"].as_str().unwrap_or("").trim();
        let semantic =
            tool == "semantic_search" || tool == "get_task_context" || a["semantic"] == true;
        let rank = crate::performance::rank(root, raw, semantic, || {
            let (relevance, direct) = g.relevance(raw);
            let q = raw.to_lowercase();
            let terms: Vec<_> = q.split_whitespace().take(20).collect();
            let mut scores = HashMap::new();
            if semantic && !q.is_empty() {
                let query = format!("query: {q}");
                let v = crate::performance::vector(&mut self.model, &query)?;
                let mut candidates = vec![];
                for (p, f) in &g.files {
                    if f.encoder != self.model.name || f.vector.len() != v.len() {
                        continue;
                    }
                    let dot =
                        |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
                    let mut score = |id: Id, vec: &[f32]| {
                        if self.model.name == crate::catalog::HYBRID {
                            let mid = v.len() / 2;
                            candidates.push((
                                id,
                                [dot(&v[..mid], &vec[..mid]), dot(&v[mid..], &vec[mid..])],
                            ));
                        } else {
                            scores.insert(id, dot(&v, vec));
                        }
                    };
                    score(g.ids[p][0], &f.vector);
                    for (&id, s) in g.ids[p].iter().zip(&f.symbols) {
                        if s.embedding.len() == v.len() {
                            score(id, &s.embedding);
                        }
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

            for (path, entry) in &g.files {
                let file = path.to_lowercase();
                let file_score = scores.get(&g.ids[path][0]).copied().unwrap_or_default();
                let file_terms: Vec<_> = terms.iter().map(|t| file.contains(t)).collect();
                for (&id, symbol) in g.ids[path].iter().zip(&entry.symbols) {
                    let similarity = scores.get(&id).copied().unwrap_or(file_score * 0.85);
                    let semantic_score = (similarity * 1000.) as i32;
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
                    let lexical = relevance.get(&id).copied().unwrap_or_default();
                    if semantic || score > 0 || direct.contains(&id) {
                        score += semantic_score + (900. * lexical / (lexical + 3.)) as i32;
                    }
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
            Ok(rank)
        })?;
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
                .take(alternatives_limit.min(4))
                .map(reference)
                .collect();
            return Ok(json!({"primary":reference(n),"alternatives":alternatives}));
        }
        let mut d = json!({"root":root,"projects":roots,"skipped":g.skipped,"hits":hits,"memory":notes,"api_links":cross});
        d.as_object_mut().unwrap().extend(g.summary());
        if tool == "get_architecture" {
            return Ok(d);
        }
        let Some(id) = a["id"].as_u64().or_else(|| rank.first().map(|x| x.2)) else {
            return Ok(d);
        };
        let n = g.nodes.get(&id).ok_or("Symbol no longer exists")?;
        let read_source = || {
            source(
                root,
                n,
                stale.map(|slot| (g.files[n["file"].as_str().unwrap()].digest.as_str(), slot)),
            )
        };
        let mode = match tool {
            "get_impact" | "find_tests" => "impact",
            "trace_flow" => "flow",
            _ => a["mode"].as_str().unwrap_or(""),
        };
        let walk = |mode: &str| {
            let mut truncated = false;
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
                                truncated = true;
                                break 'walk;
                            }
                        }
                    }
                }
                frontier = next;
            }
            (rel, truncated)
        };
        let explore = tool == "get_task_context" && a["explore"] == true;
        let (mut rel, truncated) = walk(if explore { "flow" } else { mode });
        if truncated {
            d["truncated"] = json!(true);
        }
        if tool == "find_tests" {
            rel.retain(|l| {
                let node = &l["node"];
                node["test"] == true || review::test_path(node["file"].as_str().unwrap())
            })
        }
        if tool == "get_task_context" {
            let mut files = HashSet::from([n["file"].as_str().unwrap()]);
            let mut alternatives = vec![];
            for x in hits.iter().filter(|x| **x != n) {
                if files.insert(x["file"].as_str().unwrap()) {
                    alternatives.push(x);
                    if alternatives.len() == alternatives_limit {
                        break;
                    }
                }
            }
            let related: Vec<_> = cross.iter().filter(|c| c["file"] == n["file"]).collect();
            let dependencies = if explore {
                rel.clone()
            } else {
                rel.iter().take(8).cloned().collect()
            };
            let mut response = json!({"primary":n,"alternatives":alternatives,"dependencies":dependencies,"architecture":fit(&self.tok,&notes,400),"api_links":related,"source":read_source()?});
            if explore {
                // Both views share one reverse traversal. Only send references, never caller bodies.
                let (impact, limited) = walk("impact");
                let mut tests = vec![];
                let mut callers = vec![];
                for link in impact {
                    let node = &link["node"];
                    let list = if node["test"] == true
                        || review::test_path(node["file"].as_str().unwrap_or(""))
                    {
                        &mut tests
                    } else {
                        &mut callers
                    };
                    list.push(json!({"id":node["id"],"name":node["name"],"file":node["file"],"line":node["line"],"depth":link["depth"],"type":link["type"],"via":link["via"]}));
                }
                // The outer budget decides how many references are sent.
                // Keep all direct neighbours here; the 150-node walk limit
                // is reported by graph_limited.
                response["graph_limited"] = json!(limited || truncated);
                response["tests"] = json!(tests);
                response["callers"] = json!(callers);
            }
            return Ok(response);
        }
        if tool == "get_symbol" {
            return Ok(json!({"symbol":n,"source":read_source()?}));
        }
        if tool != "dashboard" {
            return Ok(json!({"symbol":n,"links":rel,"truncated":d["truncated"]}));
        }
        d["symbol"] = n.clone();
        d["links"] = json!(rel);
        d["source"] = json!(read_source()?);
        Ok(d)
    }
}

// Reciprocal rank fusion keeps both encoders on comparable scales.
fn fuse<K: Copy + Ord + std::hash::Hash>(
    mut candidates: Vec<(K, [f32; 2])>,
    russian: bool,
) -> HashMap<K, f32> {
    let weights = if russian { [0.75, 0.25] } else { [0.45, 0.55] };
    let mut scores = HashMap::new();
    for (i, w) in weights.into_iter().enumerate() {
        candidates.sort_unstable_by(|a, b| b.1[i].total_cmp(&a.1[i]).then(a.0.cmp(&b.0)));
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

#[test]
fn verified_source_rejects_moved_or_missing_file() {
    let dir = std::env::temp_dir().join(format!("atlas-snapshot-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let dir = dir.canonicalize().unwrap();
    let root = dir.to_str().unwrap();
    let path = dir.join("sample.rs");
    let node = json!({"file":"sample.rs","name":"one","line":1,"end":1});
    let body = "fn one() {}";
    let digest = format!("v3:{}", hash(body));
    let mut stale = None;
    fs::write(&path, body).unwrap();
    assert_eq!(
        source(root, &node, Some((&digest, &mut stale))).unwrap(),
        body
    );
    assert!(stale.is_none());
    fs::write(&path, format!("fn other() {{}}\n{body}")).unwrap();
    assert!(source(root, &node, Some((&digest, &mut stale))).is_err());
    assert_eq!(stale.take().unwrap().name, "one");
    fs::remove_file(path).unwrap();
    assert!(source(root, &node, Some((&digest, &mut stale))).is_err());
    assert_eq!(stale.unwrap().path, "sample.rs");
    fs::remove_dir(dir).unwrap();
}
