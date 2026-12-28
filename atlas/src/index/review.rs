use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    process::Command,
};

#[derive(Default)]
struct Snapshot {
    declarations: BTreeMap<(String, String, usize), Decl>,
    sites: BTreeMap<String, Vec<Site>>,
    routes: BTreeSet<(String, bool)>,
    imports: HashSet<String>,
    incomplete: bool,
}
struct Decl {
    symbol: Symbol,
    digest: String,
    header: String,
    public: bool,
    arity: Option<usize>,
}
struct Site {
    name: String,
    caller: String,
    line: usize,
    test: bool,
    argc: Option<usize>,
}

fn arity(n: Node, s: &str) -> Option<usize> {
    let mut count = 0;
    for x in n.named_children(&mut n.walk()) {
        if x.is_extra() {
            continue;
        }
        if x.kind() == "self_parameter" {
            continue;
        }
        if x.kind().contains("spread")
            || x.kind().contains("splat")
            || x.kind().contains("variadic")
            || x.kind().contains("keyword")
            || text(x, s).contains(['=', '?'])
            || text(x, s).contains("...")
        {
            return None;
        }
        count += 1;
    }
    Some(count)
}

fn parse(ext: &str, s: &str) -> Option<Snapshot> {
    let mut out = Snapshot {
        ..Default::default()
    };
    if ext == "proto" {
        out.routes = routes(s).into_iter().collect();
        return Some(out);
    }
    let mut parser = Parser::new();
    parser.set_language(&language(ext)?).ok()?;
    let tree = parser.parse(s, None)?;
    out.incomplete = tree.root_node().has_error();
    let root = tree.root_node();
    // Reject route-like code inside fixtures, docstrings and comments.
    out.routes = routes_where(s, |offset| {
        let mut node = root.descendant_for_byte_range(offset, offset + 1);
        while let Some(n) = node {
            if n.kind().contains("comment") || n.kind().contains("string") {
                return false;
            }
            node = n.parent();
        }
        true
    })
    .into_iter()
    .collect();
    for child in root.named_children(&mut root.walk()) {
        if matches!(
            child.kind(),
            "use_declaration"
                | "import_statement"
                | "import_from_statement"
                | "import_declaration"
                | "preproc_include"
                | "using_directive"
                | "namespace_use_declaration"
        ) {
            out.imports.insert(
                text(child, s)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .take(240)
                    .collect(),
            );
        }
    }
    let mut syms = vec![Symbol {
        name: "<file>".into(),
        ..Default::default()
    }];
    let mut spans = BTreeMap::new();
    let mut calls = vec![];
    walk(
        ext,
        tree.root_node(),
        s,
        &mut syms,
        0,
        0,
        &mut |n, i, call| {
            if let Some(name) = call {
                calls.push((
                    i,
                    Site {
                        name: name.into(),
                        caller: String::new(),
                        line: n.start_position().row + 1,
                        test: false,
                        argc: n.child_by_field_name("arguments").and_then(|a| arity(a, s)),
                    },
                ));
                return;
            }
            let value = n
                .child_by_field_name("value")
                .filter(|v| matches!(v.kind(), "arrow_function" | "function_expression"))
                .unwrap_or(n);
            let end = value
                .child_by_field_name("body")
                .or_else(|| value.child_by_field_name("value"))
                .or_else(|| value.child_by_field_name("arguments"))
                .map_or(n.end_byte(), |b| b.start_byte());
            let mut start = n;
            while let Some(p) = start.parent().filter(|p| {
                matches!(
                    p.kind(),
                    "export_statement"
                        | "lexical_declaration"
                        | "decorated_definition"
                        | "variable_declaration"
                )
            }) {
                start = p;
            }
            let header = s[start.start_byte()..end]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            let mut owner = vec![];
            let mut parent = n.parent();
            while let Some(p) = parent {
                if let Some(id) = p.child_by_field_name("name").or_else(|| {
                    (p.kind() == "impl_item")
                        .then(|| p.child_by_field_name("type"))
                        .flatten()
                }) {
                    owner.push(text(id, s));
                }
                parent = p.parent();
            }
            owner.reverse();
            spans.insert(
                i,
                (
                    owner.join("::"),
                    hash(text(start, s)),
                    header,
                    value
                        .child_by_field_name("parameters")
                        .and_then(|a| arity(a, s)),
                ),
            );
        },
    );
    for (i, mut site) in calls {
        site.caller = syms[i].name.clone();
        site.test = syms[i].test;
        out.sites
            .entry(std::mem::take(&mut site.name))
            .or_default()
            .push(site);
    }
    let mut counts = BTreeMap::new();
    for (i, symbol) in syms.into_iter().enumerate().skip(1) {
        let Some((owner, digest, header, mut arity)) = spans.remove(&i) else {
            continue;
        };
        if matches!(ext, "py" | "pyi") && !owner.is_empty() {
            arity = None;
        }
        let public = header
            .split_whitespace()
            .take(6)
            .any(|w| matches!(w, "pub" | "public" | "export") || w.starts_with("pub("))
            || (ext == "go" && symbol.name.starts_with(char::is_uppercase))
            || (matches!(ext, "py" | "pyi") && !symbol.name.starts_with('_'));
        let name = if owner.is_empty() {
            symbol.name.clone()
        } else {
            format!("{owner}::{}", symbol.name)
        };
        let key = (name, symbol.kind.clone());
        let ordinal = counts.entry(key.clone()).or_insert(0);
        out.declarations.insert(
            (key.0, key.1, *ordinal),
            Decl {
                symbol,
                digest,
                header,
                public,
                arity,
            },
        );
        *ordinal += 1;
    }
    Some(out)
}

fn git(root: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err("Git operation failed. Check HEAD and repository access".into());
    }
    String::from_utf8(out.stdout).map_err(|_| "non-UTF8 Git data".into())
}
fn current(root: &str, path: &str, max: u64) -> Option<Snapshot> {
    let p = Path::new(root).join(path);
    let meta = p.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > max || !p.canonicalize().ok()?.starts_with(root) {
        return None;
    }
    parse(p.extension()?.to_str()?, &fs::read_to_string(&p).ok()?)
}
fn before(root: &str, path: &str, max: u64) -> Option<Snapshot> {
    let spec = format!("HEAD:{path}");
    if git(root, &["cat-file", "-s", &spec])
        .ok()?
        .trim()
        .parse::<u64>()
        .ok()?
        > max
    {
        return None;
    }
    parse(
        Path::new(path).extension()?.to_str()?,
        &git(root, &["cat-file", "blob", &spec]).ok()?,
    )
}

fn delta(row: &mut Value, key: &str, old: &HashSet<String>, new: &HashSet<String>) {
    let changes: BTreeSet<_> = new.difference(old).collect();
    if !changes.is_empty() {
        row[key] = json!(changes);
    }
}
fn location(path: &str, line: usize, name: &str) -> String {
    format!("{path}:{line} {name}")
}

struct Review<'a> {
    root: &'a str,
    graph: &'a Graph,
    max: u64,
    files: BTreeMap<String, Snapshot>,
    changed: BTreeSet<String>,
    partial: bool,
}
impl Review<'_> {
    fn impact(
        &mut self,
        d: &Decl,
        removed: bool,
        signature: bool,
        row: &mut Value,
        dependents: &mut BTreeSet<String>,
        path: &str,
    ) {
        let name = &d.symbol.name;
        let mut paths = BTreeSet::<String>::new();
        let mut tests = BTreeSet::new();
        let mut frontier = vec![name.clone()];
        let mut seen = HashSet::new();
        for depth in 0..3 {
            let mut next = vec![];
            for target in frontier {
                if !seen.insert(target.clone()) {
                    continue;
                }
                if seen.len() > 128 {
                    self.partial = true;
                    break;
                }
                for id in self.graph.callers.get(&target).into_iter().flatten() {
                    let node = &self.graph.nodes[id];
                    let file = node["file"].as_str().unwrap();
                    if self.changed.contains(file) {
                        continue;
                    }
                    if depth == 0 {
                        paths.insert(file.into());
                    }
                    let caller = node["name"].as_str().unwrap();
                    if node["test"] == true || test_path(file) {
                        tests.insert(location(
                            file,
                            node["line"].as_u64().unwrap() as usize,
                            caller,
                        ));
                    }
                    next.push(caller.to_owned());
                }
                for file in &self.changed {
                    if let Some(snapshot) = self.files.get(file) {
                        for site in snapshot.sites.get(&target).into_iter().flatten() {
                            if depth == 0 {
                                paths.insert(file.clone());
                            }
                            if site.test || test_path(file) {
                                tests.insert(location(file, site.line, &site.caller));
                            }
                            if site.caller != "<file>" {
                                next.push(site.caller.clone());
                            }
                        }
                    }
                }
            }
            frontier = next;
        }
        let mut callers = BTreeSet::new();
        let mut risks = BTreeSet::new();
        for file in paths {
            if !self.files.contains_key(&file) && !self.changed.contains(&file) {
                if self.files.len() >= 160 {
                    self.partial = true;
                    continue;
                }
                if let Some(snapshot) = current(self.root, &file, self.max) {
                    self.files.insert(file.clone(), snapshot);
                } else {
                    self.partial = true;
                }
            }
            let Some(snapshot) = self.files.get(&file) else {
                continue;
            };
            for site in snapshot.sites.get(name).into_iter().flatten() {
                if file != path {
                    dependents.insert(file.clone());
                }
                let loc = location(&file, site.line, &site.caller);
                callers.insert(loc.clone());
                if removed {
                    risks.insert(format!("{loc} removed target"));
                } else if signature
                    && let (Some(expected), Some(actual)) = (d.arity, site.argc)
                    && expected != actual
                {
                    risks.insert(format!("{loc} expected {expected}, got {actual}"));
                }
            }
        }
        for (key, values) in [
            ("callers", callers),
            ("possible_incompatible", risks),
            ("related_tests", tests),
        ] {
            if !values.is_empty() {
                row[format!("{key}_count")] = json!(values.len());
                row[key] = json!(values.iter().take(6).collect::<Vec<_>>());
            }
        }
    }
}
pub(crate) fn test_path(file: &str) -> bool {
    file.to_lowercase().split('/').any(|p| {
        matches!(p, "tests" | "test" | "spec" | "__tests__")
            || p.starts_with("test_")
            || p.contains(".test.")
            || p.contains(".spec.")
            || p.contains("_test.")
    })
}

pub(crate) fn changes(root: &str, g: &Graph, q: &str) -> Result<Value, String> {
    let diff = git(
        root,
        &[
            "diff",
            "--no-ext-diff",
            "--no-renames",
            "--name-status",
            "-z",
            "HEAD",
            "--",
        ],
    )?;
    let ignored = crate::control::ignored();
    let max = crate::control::settings()["max_kib"]
        .as_u64()
        .unwrap_or(4096)
        * 1024;
    let mut ctx = Review {
        root,
        graph: g,
        max,
        files: BTreeMap::new(),
        changed: BTreeSet::new(),
        partial: false,
    };
    let mut pending = vec![];
    let mut parts = diff.split_terminator('\0');
    while let (Some(status), Some(path)) = (parts.next(), parts.next()) {
        ctx.changed.insert(path.into());
        let skip = path.split('/').any(|p| {
            p.starts_with('.')
                || ignored.contains(p)
                || matches!(
                    p,
                    "target"
                        | "node_modules"
                        | "dist"
                        | "build"
                        | "vendor"
                        | "third_party"
                        | "coverage"
                )
        });
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("");
        if !skip && (ext == "proto" || language(ext).is_some()) {
            if ctx.files.len() >= 100 && (q.is_empty() || !path.contains(q)) {
                ctx.partial = true;
                pending.push((status, path));
                continue;
            }
            if status == "D" {
                ctx.files.insert(path.into(), Snapshot::default());
            } else if let Some(snapshot) = current(root, path, max) {
                ctx.files.insert(path.into(), snapshot);
            }
        }
        pending.push((status, path));
    }
    let mut result = vec![];
    for (status, path) in pending {
        if !q.is_empty() && !path.contains(q) {
            continue;
        }
        let mut file = json!({"file":path,"status":status,"potential_dependents":[]});
        let Some(mut new) = ctx.files.remove(path) else {
            file["skipped"] = json!("unsupported, excluded, unreadable or over limit");
            result.push(file);
            continue;
        };
        let old = if status == "A" {
            Some(Snapshot::default())
        } else {
            before(root, path, max)
        };
        let Some(old) = old else {
            ctx.files.insert(path.into(), new);
            file["skipped"] = json!("HEAD unavailable or over limit");
            result.push(file);
            continue;
        };
        if old.incomplete || new.incomplete {
            file["parse_errors"] = json!(true);
        }
        for (key, left, right) in [
            ("routes_added", &new.routes, &old.routes),
            ("routes_removed", &old.routes, &new.routes),
        ] {
            let routes: Vec<_> = left
                .difference(right)
                .map(|(route, server)| json!({"route":route,"provider":server}))
                .collect();
            if !routes.is_empty() {
                file[key] = json!(routes);
            }
        }
        delta(&mut file, "imports_added", &old.imports, &new.imports);
        delta(&mut file, "imports_removed", &new.imports, &old.imports);
        let mut symbols = vec![];
        let mut dependents = BTreeSet::new();
        let keys: BTreeSet<_> = old
            .declarations
            .keys()
            .chain(new.declarations.keys())
            .collect();
        // Keep current call sites visible while comparing this file's declarations.

        ctx.files.insert(
            path.into(),
            Snapshot {
                sites: std::mem::take(&mut new.sites),
                ..Default::default()
            },
        );
        for key in keys {
            let a = old.declarations.get(key);
            let b = new.declarations.get(key);
            if matches!((a,b),(Some(x),Some(y)) if x.digest==y.digest) {
                continue;
            }
            let d = b.or(a).unwrap();
            let signature = matches!((a,b),(Some(x),Some(y)) if x.header!=y.header);
            let change = if a.is_none() {
                "added"
            } else if b.is_none() {
                "removed"
            } else if signature {
                "signature"
            } else {
                "body"
            };
            let mut row =
                json!({"name":key.0,"change":change,"line":d.symbol.line,"end":d.symbol.end});
            if a.is_some_and(|x| x.public) || d.public {
                row["likely_public"] = json!(true);
            }
            if signature || a.is_none() || b.is_none() {
                for (field, decl) in [("before", a), ("after", b)] {
                    if let Some(x) = decl {
                        row[field] = json!(x.header.chars().take(200).collect::<String>());
                    }
                }
            }
            let empty = HashSet::new();
            let prev = a.map_or(&empty, |x| &x.symbol.calls);
            let now = b.map_or(&empty, |x| &x.symbol.calls);
            delta(&mut row, "calls_added", prev, now);
            delta(&mut row, "calls_removed", now, prev);
            ctx.impact(d, b.is_none(), signature, &mut row, &mut dependents, path);
            symbols.push(row);
        }
        symbols.sort_by_key(|r| {
            (
                r["possible_incompatible"].is_null(),
                r["change"] == "body",
                r["line"].as_u64(),
            )
        });
        if !symbols.is_empty() {
            let candidates: BTreeSet<_> = old
                .routes
                .union(&new.routes)
                .filter(|(_, server)| *server)
                .map(|(route, _)| route)
                .collect();
            if !candidates.is_empty() {
                file["possible_affected_routes"] = json!(candidates);
            }
        }
        file["potential_dependents"] = json!(dependents);
        file["symbols"] = json!(symbols);
        result.push(file);
    }
    if ctx.partial {
        for row in &mut result {
            row["partial"] = json!(true);
        }
    }
    result.sort_by_key(|r| {
        (
            r["symbols"][0]["possible_incompatible"].is_null(),
            r["symbols"].as_array().is_none_or(|s| s.is_empty()),
        )
    });
    Ok(json!(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signatures_and_optional_arguments() {
        let fixtures = parse(
            "ts",
            r#"// app.get('/example', f)
const example="app.get('/fake', f)";
app.get('/real', f);"#,
        )
        .unwrap();
        assert_eq!(fixtures.routes, BTreeSet::from([("/real".into(), true)]));
        let ts = parse(
            "ts",
            "export function save(\n user: string, force?: boolean\n) { store(user); }",
        )
        .unwrap();
        let d = ts.declarations.values().next().unwrap();
        assert!(d.public && d.header.contains("force?") && !d.header.contains("store"));
        assert_eq!(d.arity, None);
        let rs = parse("rs", "impl Auth { pub fn check(&self, x: i32){run(x);} }").unwrap();
        assert_eq!(rs.declarations.keys().next().unwrap().0, "Auth::check");
        assert_eq!(rs.declarations.values().next().unwrap().arity, Some(1));
    }
    #[test]
    fn tracked_review() {
        let root = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .join(format!("atlas-review-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let r = root.to_str().unwrap();
        git(r, &["init", "-q"]).unwrap();
        fs::write(
            root.join("lib.rs"),
            "pub fn run(x:i32){old(x);}\nfn stable(){}\nfn gone(){}",
        )
        .unwrap();
        fs::write(
            root.join("use.rs"),
            "fn start(){run(1);gone();}\n#[test] fn checks(){start();}",
        )
        .unwrap();
        fs::write(root.join("api.ts"), "app.get('/old',handler)").unwrap();
        git(r, &["add", "."]).unwrap();
        git(
            r,
            &[
                "-c",
                "user.name=Atlas",
                "-c",
                "user.email=test@example.org",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "fixture",
            ],
        )
        .unwrap();
        fs::write(
            root.join("lib.rs"),
            "use crate::newer;\npub fn run(x:i32,y:i32){newer(x,y);}\nfn stable(){}",
        )
        .unwrap();
        git(r, &["add", "lib.rs"]).unwrap();
        fs::write(root.join("api.ts"), "app.get('/new',handler)").unwrap();
        fs::write(
            root.join("use.rs"),
            "fn start(){run(1);gone();}\n#[test] fn checks(){start();}\nfn fixed(){run(1,2);}",
        )
        .unwrap();
        fs::write(root.join("untracked.rs"), "fn untracked(){}").unwrap();
        let mut g = Graph::default();
        fs::write(root.join("external.rs"), "#[test] fn external(){run(1,2);}").unwrap();
        g.insert(
            "external.rs".into(),
            File {
                rust_json_calls: true,
                digest: String::new(),
                routes: vec![],
                encoder: String::new(),
                vector: vec![],
                symbols: vec![
                    Symbol {
                        name: "external.rs".into(),
                        kind: "file".into(),
                        ..Default::default()
                    },
                    Symbol {
                        name: "external".into(),
                        line: 1,
                        test: true,
                        calls: HashSet::from(["run".into()]),
                        ..Default::default()
                    },
                ],
            },
        );
        let v = changes(r, &g, "lib.rs").unwrap();
        assert_eq!(v.as_array().unwrap().len(), 1);
        assert_eq!(v[0]["imports_added"][0], "use crate::newer;");
        let rows = v[0]["symbols"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{v}");
        let run = rows.iter().find(|x| x["name"] == "run").unwrap();
        assert_eq!(run["change"], "signature");
        assert_eq!(run["possible_incompatible_count"], 1, "{v}");
        assert_eq!(run["related_tests_count"], 2);
        assert_eq!(run["callers_count"], 3);
        assert_eq!(run["calls_added"][0], "newer");
        assert_eq!(run["calls_removed"][0], "old");
        assert!(
            rows.iter()
                .any(|x| x["change"] == "removed" && x["possible_incompatible_count"] == 1)
        );
        let api = changes(r, &g, "api.ts").unwrap();
        assert_eq!(api[0]["routes_added"][0]["route"], "/new");
        assert_eq!(api[0]["routes_removed"][0]["route"], "/old");
        fs::remove_file(root.join("lib.rs")).unwrap();
        let all = changes(r, &g, "").unwrap();
        assert_eq!(all.as_array().unwrap().len(), 3);
        assert!(
            all.as_array()
                .unwrap()
                .iter()
                .any(|x| x["status"] == "D" && x["symbols"].as_array().unwrap().len() == 3)
        );
        fs::remove_dir_all(root).unwrap();
    }
}
