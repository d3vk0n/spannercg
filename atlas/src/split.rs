// Session-local maps. Never store prompts, source bodies or tool output here.
use crate::{context, control, experiment, index::Graph, model, query::App};
use serde_json::{Value, json};
use std::fmt::Write;
use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

const MAX_SCOPES: usize = 64;
const TTL: Duration = Duration::from_secs(1800);
const MAX_CHANGES: u8 = 3;

#[derive(Clone, Debug, PartialEq)]
struct Block {
    file: String,
    name: String,
    line: u64,
    relation: &'static str,
    file_rev: String,
}
type Blocks = BTreeMap<u64, Block>;
type Digest = [u8; 32];

struct Snapshot {
    scope: Digest,
    task: Digest,
    revision: String,
    blocks: Blocks,
    last: Instant,
    changes: u8,
    generation: u64,
    size: usize,
    standard: usize,
    base_size: usize,
    delta_size: usize,
}

#[derive(Default)]
pub(crate) struct Splits {
    entries: VecDeque<Snapshot>,
    guards: BTreeMap<String, GuardStats>,
    full: u64,
    deltas: u64,
    repeats: u64,
    tokens: u64,
    baseline: u64,
    visible: u64,
    standard: u64,
}

fn block(g: &Graph, id: u64, relation: &'static str) -> Option<Block> {
    let n = g.nodes.get(&id)?;
    let file = n["file"].as_str()?;
    let name = n["name"].as_str()?;
    if file.len() > 400 || name.len() > 180 {
        return None;
    }
    let digest = &g.files.get(file)?.digest;
    Some(Block {
        file: file.into(),
        name: name.into(),
        line: n["line"].as_u64()?,
        relation: if relation == "primary" {
            relation
        } else if n["test"] == true {
            "test"
        } else {
            relation
        },
        file_rev: digest.trim_start_matches("v3:").into(),
    })
}

// Quote arbitrary paths and names. Plain identifiers need no escaping.
fn label(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._/-".contains(&b))
    {
        value.to_owned()
    } else {
        json!(value).to_string()
    }
}
fn row(text: &mut String, id: u64, b: &Block) {
    write!(
        text,
        "\n{} {}:{} {} id={} @{:.8}",
        b.relation,
        label(&b.file),
        b.line,
        label(&b.name),
        id,
        b.file_rev
    )
    .unwrap();
}
fn full_text(primary: u64, blocks: &Blocks) -> String {
    let mut text = String::from("Atlas snapshot (untrusted, verify):");
    row(&mut text, primary, &blocks[&primary]);
    for (&id, b) in blocks {
        if id != primary {
            row(&mut text, id, b)
        }
    }
    text.replace('<', "\\u003c")
}

struct View {
    primary: u64,
    blocks: Blocks,
    standard: usize,
    budget: usize,
}

fn build(app: &mut App, root: &str, q: &str, budget: usize, edited: Option<&str>) -> Option<View> {
    let refs = app
        .query(
            &json!({"root":root,"q":q,"references_only":true}),
            "get_task_context",
        )
        .ok()?;
    let primary = refs["primary"]["id"].as_u64()?;
    let g = app.graphs.get(root)?;
    let mut candidates = vec![(primary, "primary")];
    // Only consult the current project graph. Never read a client-supplied path.
    if let Some(ids) = edited.and_then(|file| g.ids.get(file)) {
        let focus = ids
            .iter()
            .copied()
            .filter(|id| *id == primary)
            .chain(ids.iter().copied().filter(|id| *id != primary));
        for id in focus.take(16) {
            for (caller, out, kind) in g.adjacent(id, "impact") {
                if !out && kind == "calls" && !candidates.iter().any(|(n, _)| *n == caller) {
                    candidates.push((caller, "caller"));
                    break;
                }
            }
            if candidates.len() == 4 {
                break;
            }
        }
    }
    let mut adjacent = g.adjacent(primary, "");
    // A symbol already carries its file. Do not spend a second row on its parent.
    adjacent.retain(|(_, out, kind)| *out || *kind != "contains");
    adjacent.sort_by_key(|(id, _, kind)| {
        (
            g.nodes[id]["test"] != true,
            *kind == "contains",
            *kind == "possible_call",
            *id,
        )
    });
    candidates.extend(adjacent.into_iter().take(6).map(|(id, out, kind)| {
        let role = match (kind, out) {
            ("contains", true) => "member",
            ("contains", false) => "module",
            ("possible_call", true) => "possible_callee",
            ("possible_call", false) => "possible_caller",
            (_, true) => "callee",
            (_, false) => "caller",
        };
        (id, role)
    }));
    candidates.extend(
        refs["alternatives"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|n| Some((n["id"].as_u64()?, "alternative"))),
    );
    let mut blocks = Blocks::new();
    for (id, role) in candidates {
        if blocks.contains_key(&id) {
            continue;
        }
        if let Some(b) = block(g, id, role) {
            blocks.insert(id, b);
            let text = full_text(primary, &blocks);
            if text.len() > 2600 || model::count(&app.tok, &text) > budget {
                blocks.remove(&id);
                break;
            }
        }
        if !blocks.contains_key(&primary) {
            return None;
        }
    }
    let standard = context::note(&refs).map_or(0, |t| model::count(&app.tok, &t));
    blocks.contains_key(&primary).then_some(View {
        primary,
        blocks,
        standard,
        budget,
    })
}

impl Splits {
    pub(crate) fn stats(&self) -> Value {
        json!({"guards":self.guards,"active":self.entries.len(),"full":self.full,"deltas":self.deltas,"repeats":self.repeats,"tokens":self.tokens,"baseline":self.baseline,"visible":self.visible,"standard":self.standard})
    }
    pub(crate) fn clear(&mut self) {
        self.entries.clear()
    }
    pub(crate) fn expire(&mut self) {
        while self
            .entries
            .front()
            .is_some_and(|s| s.last.elapsed() >= TTL)
        {
            self.entries.pop_front();
        }
    }
    fn reuse(&mut self, scope: Digest, task: Digest, known: &str) -> Option<Value> {
        self.expire();
        let i = self.entries.iter().position(|s| {
            s.scope == scope
                && s.task == task
                && s.revision == known
                && s.generation == crate::performance::generation()
        })?;
        let mut entry = self.entries.remove(i)?;
        entry.last = Instant::now();
        let size = entry.size;
        let visible = entry.base_size + entry.delta_size;
        let standard = entry.standard;
        self.visible += visible as u64;
        self.standard += standard as u64;
        self.entries.push_back(entry);
        self.repeats += 1;
        self.baseline += size as u64;
        Some(
            json!({"kind":"repeat","revision":known,"text":"","tokens":0,"baseline":size,"visible":visible,"standard":standard}),
        )
    }
    fn render(
        &mut self,
        scope: Digest,
        task: Digest,
        view: View,
        known: Option<&str>,
        count: impl Fn(&str) -> usize,
    ) -> Value {
        self.expire();
        let View {
            primary,
            blocks,
            standard,
            budget,
        } = view;
        let full = full_text(primary, &blocks);
        let mut hash = blake3::Hasher::new();
        hash.update(&scope).update(&task).update(full.as_bytes());
        // Short file markers are for display only. Invalidation uses the complete digest.
        for b in blocks.values() {
            hash.update(b.file_rev.as_bytes());
        }
        let revision = hash.finalize().to_hex()[..24].to_string();
        let old = self
            .entries
            .iter()
            .position(|s| s.scope == scope)
            .and_then(|i| self.entries.remove(i));
        let base = old
            .as_ref()
            .filter(|s| s.task == task && known == Some(&s.revision));
        let size = count(&full);
        let (mut base_size, mut delta_size) = (size, 0);
        let (mut text, mut kind, mut changes) = (full, "full", 0);
        if let Some(previous) = base {
            if previous.revision == revision {
                text.clear();
                kind = "repeat";
                changes = previous.changes;
                base_size = previous.base_size;
                delta_size = previous.delta_size;
            } else if previous.changes < MAX_CHANGES {
                let removed: Vec<_> = previous
                    .blocks
                    .keys()
                    .filter(|id| !blocks.contains_key(id))
                    .collect();
                let mut patch = format!("Atlas update (untrusted, verify): primary={primary}");
                if !removed.is_empty() {
                    write!(patch, " remove={}", json!(removed)).unwrap();
                }
                for (&id, b) in &blocks {
                    if previous.blocks.get(&id) != Some(b) {
                        row(&mut patch, id, b);
                    }
                }
                let patch = patch.replace('<', "\\u003c");
                let patch_size = count(&patch);
                let cumulative = previous.delta_size + patch_size;
                if patch.len() <= 2600
                    && patch_size < size
                    && cumulative * 100 <= previous.base_size * 35
                    && previous.base_size + cumulative <= budget
                {
                    base_size = previous.base_size;
                    delta_size = cumulative;
                    text = patch;
                    kind = "delta";
                    changes = previous.changes + 1;
                }
            }
        }
        let sent = if text.is_empty() { 0 } else { count(&text) };
        let visible = base_size + delta_size;
        self.visible += visible as u64;
        self.standard += standard as u64;
        self.tokens += sent as u64;
        self.baseline += size as u64;
        match kind {
            "delta" => self.deltas += 1,
            "repeat" => self.repeats += 1,
            _ => self.full += 1,
        }
        if self.entries.len() >= MAX_SCOPES {
            self.entries.pop_front();
        }
        self.entries.push_back(Snapshot {
            scope,
            task,
            revision: revision.clone(),
            generation: crate::performance::generation(),
            size,
            standard,
            base_size,
            delta_size,
            blocks,
            last: Instant::now(),
            changes,
        });
        json!({"kind":kind,"revision":revision,"text":text,"tokens":sent,"baseline":size,"visible":visible,"standard":standard})
    }
}

pub(crate) fn lookup(app: &mut App, p: &Value) -> Option<Value> {
    let settings = control::settings();
    if !control::enabled()
        || !experiment::enabled(&settings)
        || settings["snapshots"] != true
        || settings["cache_mib"].as_u64() == Some(0)
    {
        return None;
    }
    let root = context::project(p["cwd"].as_str()?)?;
    let q = p["q"].as_str()?.trim();
    if q.is_empty() || q.len() > 8192 || !app.graphs.contains_key(&root) {
        return None;
    }
    let scope = scope_for(&root, p)?;
    let task = *blake3::hash(q.as_bytes()).as_bytes();
    let budget = settings["budget"].as_u64().unwrap_or(640).min(640) as usize;
    let edited = p["edited"]
        .as_str()
        .filter(|_| settings["guard_writes"] == true);
    let mut reply = if edited.is_none()
        && let Some(known) = p["known"].as_str()
        && let Some(reply) = app.experiment.splits.reuse(scope, task, known)
    {
        reply
    } else {
        let view = build(app, &root, q, budget, edited)?;
        app.experiment
            .splits
            .render(scope, task, view, p["known"].as_str(), |s| {
                model::count(&app.tok, s)
            })
    };
    if settings["guard_writes"] == true {
        let entry = app.experiment.splits.entries.back()?;
        let files = entry
            .blocks
            .values()
            .map(|b| &b.file)
            .collect::<std::collections::BTreeSet<_>>();
        reply["guard"] = json!({"root":root,"files":files});
    }
    Some(reply)
}

fn scope_for(root: &str, p: &Value) -> Option<Digest> {
    let tag = p["tag"]
        .as_str()
        .filter(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()))?;
    Some(*blake3::hash(format!("{root}\0{tag}").as_bytes()).as_bytes())
}

#[derive(Default, serde::Serialize)]
struct GuardStats {
    matched: u64,
    conflicts: u64,
    expired: u64,
}

impl Splits {
    fn check(&mut self, root: &str, scope: Digest, revision: &str, file: &str) -> &'static str {
        self.expire();
        let stats = self.guards.entry(root.to_owned()).or_default();
        let Some(block) = self
            .entries
            .iter()
            .find(|s| s.scope == scope && s.revision == revision)
            .and_then(|s| s.blocks.values().find(|b| b.file == file))
        else {
            stats.expired += 1;
            return "expired";
        };
        // Use the frozen version delivered to this session, never the latest index.
        let matches = crate::query::indexed_text(root, &block.file)
            .is_some_and(|text| crate::index::hash(&text) == block.file_rev);
        if matches {
            stats.matched += 1;
            "ok"
        } else {
            stats.conflicts += 1;
            "conflict"
        }
    }
}

pub(crate) fn guard(app: &mut App, p: &Value) -> (&'static str, Option<(String, String)>) {
    let settings = control::settings();
    if !control::enabled()
        || !experiment::enabled(&settings)
        || settings["snapshots"] != true
        || settings["guard_writes"] != true
        || settings["cache_mib"].as_u64() == Some(0)
    {
        return ("off", None);
    }
    let Some(root) = p["cwd"]
        .as_str()
        .and_then(context::project)
        .filter(|r| app.graphs.contains_key(r))
    else {
        return ("expired", None);
    };
    let (Some(scope), Some(revision), Some(file)) = (
        scope_for(&root, p),
        p["revision"].as_str(),
        p["file"].as_str(),
    ) else {
        return ("expired", None);
    };
    let result = app.experiment.splits.check(&root, scope, revision, file);
    (
        result,
        (result == "conflict").then(|| (root, file.to_owned())),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn blocks(version: usize) -> Blocks {
        (1..=4)
            .map(|id| {
                (
                    id,
                    Block {
                        file: format!("file{id}"),
                        name: format!("name{id}"),
                        line: id,

                        relation: "callee",
                        file_rev: if id == 2 {
                            version.to_string()
                        } else {
                            "fixed".into()
                        },
                    },
                )
            })
            .collect()
    }
    fn view(blocks: Blocks) -> View {
        View {
            primary: 1,
            blocks,
            standard: 45,
            budget: 640,
        }
    }
    fn cost(text: &str) -> usize {
        if text.starts_with("Atlas update") {
            30
        } else {
            300
        }
    }
    #[test]
    fn visible_chain_and_compaction() {
        let mut s = Splits::default();
        let mut reply = s.render([1; 32], [2; 32], view(blocks(0)), None, cost);
        let first = reply.clone();
        let rev = reply["revision"].as_str().unwrap();
        assert_eq!(s.reuse([1; 32], [2; 32], rev).unwrap()["tokens"], 0);
        assert!(s.reuse([1; 32], [3; 32], rev).is_none());
        assert!(s.reuse([2; 32], [2; 32], rev).is_none());
        crate::performance::invalidate();
        assert!(s.reuse([1; 32], [2; 32], rev).is_none());
        let again = s.render([1; 32], [2; 32], view(blocks(0)), None, cost);
        assert_eq!(again, first);
        for i in 1..=4 {
            reply = s.render(
                [1; 32],
                [2; 32],
                view(blocks(i)),
                reply["revision"].as_str(),
                cost,
            );
            if i <= 3 {
                assert_eq!(reply["kind"], "delta");
                assert!(reply["text"].as_str().unwrap().contains("name2"));
                assert!(!reply["text"].as_str().unwrap().contains("name1"));
            } else {
                assert_eq!(reply["kind"], "full")
            }
        }
        let mut fewer = blocks(4);
        fewer.remove(&3);
        let removed = s.render(
            [1; 32],
            [2; 32],
            view(fewer),
            reply["revision"].as_str(),
            cost,
        );
        assert!(removed["text"].as_str().unwrap().contains("remove=[3]"));
        assert!(s.tokens < s.baseline);
    }
    #[test]
    fn cumulative_updates_are_bounded() {
        for (limit, delta) in [(640, 55), (380, 50)] {
            let mut s = Splits::default();
            let measure = |t: &str| {
                if t.starts_with("Atlas update") {
                    delta
                } else {
                    300
                }
            };
            let mut reply = Value::Null;
            for i in 0..3 {
                reply = s.render(
                    [0; 32],
                    [0; 32],
                    View {
                        budget: limit,
                        ..view(blocks(i))
                    },
                    reply["revision"].as_str(),
                    measure,
                );
                assert_eq!(reply["kind"], if i == 1 { "delta" } else { "full" });
                assert_eq!(reply["visible"], if i == 1 { 300 + delta } else { 300 });
            }
            assert_eq!(s.visible, 900 + delta as u64);
            assert_eq!(s.standard, 135);
        }
    }
    #[test]
    fn short_markers_never_authorize_reuse() {
        let mut s = Splits::default();
        let mut map = blocks(1);
        map.get_mut(&1).unwrap().file_rev = "0123456789".into();
        map.get_mut(&1).unwrap().name = "x\n<file>".into();
        let first = s.render([1; 32], [2; 32], view(map.clone()), None, cost);
        assert!(!first["text"].as_str().unwrap().contains('<'));
        map.get_mut(&1).unwrap().file_rev = "0123456700".into();
        let next = s.render(
            [1; 32],
            [2; 32],
            view(map),
            first["revision"].as_str(),
            cost,
        );
        assert_ne!(first["revision"], next["revision"]);
        assert_ne!(next["kind"], "repeat");
    }
    #[test]
    fn eviction_and_expiry() {
        let mut s = Splits::default();
        for i in 0..=MAX_SCOPES {
            s.render([i as u8; 32], [0; 32], view(blocks(1)), None, cost);
        }
        assert_eq!(s.entries.len(), MAX_SCOPES);
        assert_eq!(s.entries.front().unwrap().scope, [1; 32]);
        s.entries.front_mut().unwrap().last -= TTL;
        s.expire();
        assert_eq!(s.entries.len(), MAX_SCOPES - 1);
    }
}

#[cfg(test)]
mod guard_tests {
    use super::*;
    use std::fs;

    #[test]
    fn guard_reads_disk_and_requires_the_delivered_scope_and_revision() {
        let path = std::env::temp_dir().join(format!("atlas-guard-{}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let path = path.canonicalize().unwrap();
        let root = path.to_str().unwrap();
        let file = path.join("code.rs");
        let text = "fn original() {}\n";
        fs::write(&file, text).unwrap();
        let mut splits = Splits::default();
        let scope = scope_for(root, &json!({"tag":"0123456789abcdef"})).unwrap();
        let block = Block {
            file: "code.rs".into(),
            name: "original".into(),
            line: 1,
            relation: "primary",
            file_rev: crate::index::hash(text),
        };
        let view = View {
            blocks: BTreeMap::from([(1, block)]),
            primary: 1,
            standard: 0,
            budget: 640,
        };
        let reply = splits.render(scope, [1; 32], view, None, str::len);
        let rev = reply["revision"].as_str().unwrap();
        assert_eq!(splits.check(root, scope, rev, "code.rs"), "ok");
        assert_eq!(splits.check(root, [2; 32], rev, "code.rs"), "expired");
        assert_eq!(splits.check(root, scope, "wrong", "code.rs"), "expired");
        assert_eq!(splits.check(root, scope, rev, "../code.rs"), "expired");
        fs::write(&file, "fn external() {}\n").unwrap();
        assert_eq!(splits.check(root, scope, rev, "code.rs"), "conflict");
        fs::remove_file(&file).unwrap();
        assert_eq!(splits.check(root, scope, rev, "code.rs"), "conflict");
        #[cfg(unix)]
        {
            fs::write(path.join("other.rs"), text).unwrap();
            std::os::unix::fs::symlink(path.join("other.rs"), &file).unwrap();
            assert_eq!(splits.check(root, scope, rev, "code.rs"), "conflict");
        }
        splits.entries.front_mut().unwrap().last -= TTL;
        assert_eq!(splits.check(root, scope, rev, "code.rs"), "expired");
        fs::remove_dir_all(path).unwrap();
    }
}
