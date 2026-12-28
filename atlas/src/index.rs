use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::Write,
    path::Path,
    sync::LazyLock,
};
use tree_sitter::{Language, Node, Parser};

pub fn atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().unwrap();
    fs::create_dir_all(dir)?;
    let tmp = path.with_extension("tmp");
    let mut f = fs::File::create(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    fs::rename(tmp, path)?;
    #[cfg(unix)]
    fs::File::open(dir)?.sync_all()?;
    Ok(())
}
pub fn hash(s: &str) -> String {
    blake3::hash(s.as_bytes()).to_hex().to_string()
}
#[derive(Serialize, Deserialize, Clone, Default)]
pub struct Symbol {
    pub name: String,
    pub kind: String,
    pub line: usize,
    pub end: usize,
    pub signature: String,
    pub test: bool,
    pub context: String,
    pub embedding: Vec<f32>,
    pub calls: HashSet<String>,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct File {
    #[serde(default)]
    rust_json_calls: bool,
    pub digest: String,
    pub symbols: Vec<Symbol>,
    pub routes: Vec<(String, bool)>,
    pub vector: Vec<f32>,
    #[serde(default = "e5")]
    pub encoder: String,
}
fn e5() -> String {
    "e5".into()
}
fn language(ext: &str) -> Option<Language> {
    Some(match ext {
        "ts" | "mts" | "cts" => tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        "tsx" => tree_sitter_typescript::LANGUAGE_TSX.into(),
        "js" | "jsx" | "mjs" | "cjs" => tree_sitter_javascript::LANGUAGE.into(),
        "rs" => tree_sitter_rust::LANGUAGE.into(),
        "go" => tree_sitter_go::LANGUAGE.into(),
        "py" | "pyi" => tree_sitter_python::LANGUAGE.into(),
        "java" => tree_sitter_java::LANGUAGE.into(),
        "c" | "h" => tree_sitter_c::LANGUAGE.into(),
        "cpp" | "hpp" | "cc" => tree_sitter_cpp::LANGUAGE.into(),
        "cs" => tree_sitter_c_sharp::LANGUAGE.into(),
        "php" => tree_sitter_php::LANGUAGE_PHP.into(),
        "rb" => tree_sitter_ruby::LANGUAGE.into(),
        _ => return None,
    })
}
fn text<'a>(n: Node, s: &'a str) -> &'a str {
    &s[n.byte_range()]
}
fn last_ident(mut n: Node, s: &str) -> String {
    while let Some(c) = n
        .child_by_field_name("field")
        .or_else(|| n.child_by_field_name("property"))
        .or_else(|| n.child_by_field_name("declarator"))
        .or_else(|| n.child_by_field_name("name"))
    {
        n = c
    }
    text(n, s)
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
        .filter(|v| !v.is_empty())
        .next_back()
        .unwrap_or("")
        .into()
}
fn metadata(n: Node, s: &str, ext: &str, name: &str) -> (bool, String) {
    let mut test = match ext {
        "py" | "pyi" => {
            n.kind() == "function_definition"
                && (name.starts_with("test_")
                    || (name.starts_with("test")
                        && n.parent().and_then(|p| p.parent()).is_some_and(|p| {
                            p.kind() == "class_definition"
                                && p.child_by_field_name("superclasses")
                                    .is_some_and(|x| text(x, s).contains("TestCase"))
                        })))
        }
        "go" => {
            n.kind() == "function_declaration"
                && name
                    .strip_prefix("Test")
                    .is_some_and(|r| !r.starts_with(char::is_lowercase))
                && n.child_by_field_name("parameters")
                    .is_some_and(|p| text(p, s).contains("testing.T"))
        }
        _ => false,
    };
    let mut doc = String::new();
    let mut prev = n.prev_named_sibling();
    while let Some(a) = prev {
        let t = text(a, s);
        if ext == "rs" && a.kind() == "attribute_item" {
            let attr = t
                .trim_start_matches("#[")
                .split(['(', ']'])
                .next()
                .unwrap_or("")
                .trim();
            test |= attr == "test" || attr.ends_with("::test");
        } else if a.kind().contains("comment") && doc.len() < 256 {
            doc = format!("{} {}", t.chars().take(200).collect::<String>(), doc);
        } else {
            break;
        }
        prev = a.prev_named_sibling();
    }
    if ext == "java"
        && let Some(m) = n.named_child(0).filter(|m| m.kind() == "modifiers")
    {
        test = m.named_children(&mut m.walk()).any(|a| {
            a.kind().contains("annotation")
                && a.child_by_field_name("name")
                    .is_some_and(|x| last_ident(x, s) == "Test")
        });
    }
    if let Some(body) = n.child_by_field_name("body") {
        if ext == "py"
            && let Some(lit) = body
                .named_child(0)
                .and_then(|x| x.named_child(0))
                .filter(|x| x.kind() == "string")
        {
            doc = text(lit, s).chars().take(200).collect();
        }
        let mut cursor = body.walk();
        let mut ids = vec![];
        for _ in 0..160 {
            let x = cursor.node();
            if x.kind().ends_with("identifier") && !ids.contains(&text(x, s)) {
                ids.push(text(x, s));
            }
            if ids.len() == 16 {
                break;
            }
            if cursor.goto_first_child() {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    return (test, format!("{doc} {}", ids.join(" ")));
                }
            }
        }
        doc.push_str(&format!(" {}", ids.join(" ")));
    }
    (test, doc)
}
pub(crate) mod review;
fn visit(ext: &str, n: Node, s: &str, syms: &mut Vec<Symbol>, parent: usize, depth: usize) {
    walk(ext, n, s, syms, parent, depth, &mut |_, _, _| {});
}
// Review observes exact declaration spans and call sites without changing stored snapshots.
fn walk(
    ext: &str,
    n: Node,
    s: &str,
    syms: &mut Vec<Symbol>,
    mut parent: usize,
    depth: usize,
    observe: &mut impl FnMut(Node, usize, Option<&str>),
) {
    if depth > 350 {
        return;
    }
    let original_parent = parent;
    let k = n.kind();
    if matches!(
        k,
        "function_declaration"
            | "function_definition"
            | "function_item"
            | "function_signature_item"
            | "method_definition"
            | "method_declaration"
            | "method_signature"
            | "method"
            | "singleton_method"
            | "class_declaration"
            | "class_definition"
            | "class"
            | "interface_declaration"
            | "type_alias_declaration"
            | "type_spec"
            | "type_item"
            | "struct_item"
            | "enum_item"
            | "trait_item"
            | "enum_declaration"
            | "struct_specifier"
            | "class_specifier"
            | "constructor_declaration"
            | "local_function_statement"
            | "const_item"
            | "variable_declarator"
            | "lexical_declaration"
            | "test_declaration"
    ) && let Some(id) = n
        .child_by_field_name("name")
        .or_else(|| n.child_by_field_name("declarator"))
    {
        let name = last_ident(id, s);
        if !name.is_empty()
            && (k != "variable_declarator"
                || parent == 0
                || n.child_by_field_name("value")
                    .is_some_and(|x| matches!(x.kind(), "arrow_function" | "function_expression")))
        {
            let (test, doc) = metadata(n, s, ext, &name);
            let owner = n
                .parent()
                .filter(|x| x.kind() == "declaration_list")
                .and_then(|x| x.parent())
                .and_then(|x| {
                    x.child_by_field_name("type")
                        .or_else(|| x.child_by_field_name("name"))
                })
                .map(|x| text(x, s))
                .unwrap_or(&syms[parent].name);
            let context = format!("{owner} {doc}");
            parent = syms.len();
            syms.push(Symbol {
                name,
                test,
                context,
                kind: k.into(),
                line: n.start_position().row + 1,
                end: n.end_position().row + 1,
                signature: text(n, s)
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(240)
                    .collect(),
                ..Default::default()
            });
        }
    }
    if matches!(
        k,
        "call_expression"
            | "call"
            | "method_invocation"
            | "invocation_expression"
            | "new_expression"
            | "function_call_expression"
            | "member_call_expression"
            | "scoped_call_expression"
    ) && let Some(f) = n
        .child_by_field_name("function")
        .or_else(|| n.child_by_field_name("name"))
        .or_else(|| n.child_by_field_name("constructor"))
        .or_else(|| n.child_by_field_name("method"))
    {
        let name = last_ident(f, s);
        if matches!(
            ext,
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts"
        ) && matches!(name.as_str(), "test" | "it" | "describe")
            && f.kind() == "identifier"
            && let Some(args) = n.child_by_field_name("arguments")
            && let Some(title) = args
                .named_child(0)
                .filter(|x| matches!(x.kind(), "string" | "template_string"))
            && args
                .named_children(&mut args.walk())
                .any(|x| matches!(x.kind(), "arrow_function" | "function_expression"))
        {
            parent = syms.len();
            syms.push(Symbol {
                name: text(title, s)
                    .trim_matches(['\'', '"', '`'])
                    .chars()
                    .take(160)
                    .collect(),
                kind: "test_declaration".into(),
                test: true,
                line: n.start_position().row + 1,
                end: n.end_position().row + 1,
                ..Default::default()
            });
        } else if !name.is_empty() {
            observe(n, parent, Some(&name));
            syms[parent].calls.insert(name);
        }
    }
    // Rust macro arguments are token trees, not call_expression nodes.
    // Only inspect expression positions in json!, never strings or other DSLs.
    if ext == "rs"
        && k == "identifier"
        && n.next_sibling()
            .is_some_and(|x| x.kind() == "token_tree" && text(x, s).starts_with('('))
    {
        let mut ancestor = n.parent();
        while let Some(tree) = ancestor.filter(|t| t.kind() == "token_tree") {
            ancestor = tree.parent();
        }
        if ancestor
            .filter(|m| m.kind() == "macro_invocation")
            .and_then(|m| m.child_by_field_name("macro"))
            .is_some_and(|m| last_ident(m, s) == "json")
        {
            syms[parent].calls.insert(text(n, s).to_owned());
        }
    }
    if parent != original_parent {
        observe(n, parent, None);
    }
    let mut c = n.walk();
    for child in n.named_children(&mut c) {
        walk(ext, child, s, syms, parent, depth + 1, observe)
    }
}
static ROUTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)([\w.]+)\s*\(\s*["'`](/[^"'`?\s]{1,180})"#).unwrap());
static PARAM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\$?\{[^}]+\}|:[a-zA-Z_]\w*|<[^>]+>"#).unwrap());
static EVENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b(publish|emit|subscribe|on|consume)\s*\(\s*["']([\w.:-]{2,120})["']"#)
        .unwrap()
});
static RPC: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\brpc\s+(\w+)\s*\(").unwrap());
static CLIENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b\w*(?:client|stub)\.(\w+)\s*\(").unwrap());
fn routes(s: &str) -> Vec<(String, bool)> {
    routes_where(s, |_| true)
}
fn routes_where(s: &str, accept: impl Fn(usize) -> bool) -> Vec<(String, bool)> {
    let code = |m: &regex::Captures<'_>| accept(m.get(0).unwrap().start());
    ROUTE
        .captures_iter(s)
        .filter(code)
        .filter_map(|m| {
            let fun = m[1].to_lowercase();
            let (obj, verb) = fun.rsplit_once('.').unwrap_or(("", &fun));
            if !matches!(
                verb,
                "get" | "post" | "put" | "delete" | "patch" | "route" | "fetch"
            ) {
                return None;
            }
            let server = matches!(obj, "app" | "router" | "server" | "fastify" | "api")
                || obj.ends_with("router")
                || obj.is_empty() && verb != "fetch";
            Some((
                PARAM
                    .replace_all(m[2].trim_end_matches('/'), ":id")
                    .to_string(),
                server,
            ))
        })
        .chain(EVENT.captures_iter(s).filter(code).map(|m| {
            (
                format!("event:{}", &m[2]),
                matches!(m[1].to_lowercase().as_str(), "on" | "subscribe" | "consume"),
            )
        }))
        .chain(
            RPC.captures_iter(s)
                .filter(code)
                .map(|m| (format!("rpc:{}", m[1].to_lowercase()), true)),
        )
        .chain(
            CLIENT
                .captures_iter(s)
                .filter(code)
                .map(|m| (format!("rpc:{}", m[1].to_lowercase()), false)),
        )
        .take(256)
        .collect()
}
pub fn shard(root: &str, path: &str) -> std::path::PathBuf {
    format!("data/{}/{}.zst", hash(root), hash(path)).into()
}
pub fn save(root: &str, path: &str, f: &File) -> std::io::Result<()> {
    atomic(
        &shard(root, path),
        &zstd::encode_all(serde_json::to_vec(f)?.as_slice(), 2)?,
    )
}
pub type Id = u64;
#[derive(Default)]
pub struct Graph {
    pub(crate) pending_files: std::collections::BTreeSet<String>,
    pub(crate) pending_functions: std::collections::BTreeMap<String, Vec<usize>>,
    pub(crate) lexicon: crate::search::Lexicon,
    pub files: HashMap<String, File>,
    pub nodes: HashMap<Id, Value>,
    pub names: HashMap<String, HashSet<Id>>,
    pub callers: HashMap<String, HashSet<Id>>,
    pub ids: HashMap<String, Vec<Id>>,
    pub skipped: usize,
    pub restored: usize,
}
impl Graph {
    pub fn summary(&self) -> serde_json::Map<String, Value> {
        let edges: usize = self
            .callers
            .iter()
            .filter(|(k, _)| self.names.get(*k).is_some_and(|s| !s.is_empty()))
            .map(|(_, v)| v.len())
            .sum::<usize>()
            + self.nodes.len()
            - self.files.len();
        serde_json::Map::from_iter([
            ("files".into(), json!(self.files.len())),
            ("nodes".into(), json!(self.nodes.len())),
            ("edges".into(), json!(edges)),
            (
                "embedded".into(),
                json!(self.files.values().filter(|f| !f.vector.is_empty()).count()),
            ),
            ("restored".into(), json!(self.restored)),
        ])
    }

    fn remove(&mut self, path: &str) {
        self.pending_files.remove(path);
        self.pending_functions.remove(path);
        if let Some(old) = self.files.remove(path) {
            for (id, s) in self.ids.remove(path).unwrap().into_iter().zip(old.symbols) {
                self.nodes.remove(&id);
                self.lexicon.remove(id);
                self.names.get_mut(&s.name).unwrap().remove(&id);
                for n in s.calls {
                    self.callers.get_mut(&n).unwrap().remove(&id);
                }
            }
        }
    }
    fn insert(&mut self, path: String, f: File) {
        self.remove(&path);
        let mut ids = vec![];
        for (i, s) in f.symbols.iter().enumerate() {
            let id =
                u64::from_str_radix(&hash(&format!("{path}:{i}:{}", s.name))[..13], 16).unwrap();
            self.lexicon
                .insert(id, &format!("{path} {} {} {}", s.name, s.name, s.signature));
            self.nodes.insert(id,json!({"test":s.test,"name":s.name,"id":id,"kind":s.kind,"file":path,"line":s.line,"end":s.end,"signature":s.signature}));
            self.names.entry(s.name.clone()).or_default().insert(id);
            for n in &s.calls {
                self.callers.entry(n.clone()).or_default().insert(id);
            }
            ids.push(id);
        }
        self.ids.insert(path.clone(), ids);
        self.files.insert(path.clone(), f);
        self.schedule(&path);
    }
    pub(crate) fn schedule(&mut self, path: &str) {
        let f = &self.files[path];
        if f.vector.is_empty() {
            self.pending_files.insert(path.to_owned());
        }
        let mut jobs: Vec<_> = f
            .symbols
            .iter()
            .enumerate()
            .filter(|(_, s)| s.callable() && s.embedding.is_empty())
            .map(|(i, _)| i)
            .collect();
        // Cover large declarations first, including those beyond the file summary.
        jobs.sort_by_key(|&i| f.symbols[i].end.saturating_sub(f.symbols[i].line));
        if !jobs.is_empty() {
            self.pending_functions.insert(path.to_owned(), jobs);
        }
    }
    pub fn sync(&mut self, root: &str) -> Vec<String> {
        self.scan(root, None)
    }
    pub fn scan(&mut self, root: &str, paths: Option<&HashSet<String>>) -> Vec<String> {
        let mut keep = HashSet::new();
        let mut changed = vec![];
        self.skipped = 0;
        let encoder = crate::model::selected();
        let max_size = crate::control::settings()["max_kib"]
            .as_u64()
            .unwrap_or(4096)
            * 1024;
        let excludes = crate::control::ignored();
        let walker = ignore::WalkBuilder::new(root)
            .require_git(false)
            .filter_entry(move |e| {
                if e.depth() > 0 && excludes.contains(e.file_name().to_str().unwrap_or("")) {
                    return false;
                }
                !matches!(
                    e.file_name().to_str(),
                    Some(
                        "target"
                            | "node_modules"
                            | "dist"
                            | "build"
                            | "vendor"
                            | "third_party"
                            | "coverage"
                    )
                )
            })
            .build();
        let mut failed = false;
        for entry in walker {
            let Ok(e) = entry else {
                failed = true;
                continue;
            };
            if !e.file_type().is_some_and(|t| t.is_file()) {
                continue;
            }
            let p = e.path();
            let ext = p.extension().and_then(|v| v.to_str()).unwrap_or("");
            let lang = language(ext);
            if lang.is_none() && ext != "proto" {
                continue;
            };
            let path = p.strip_prefix(root).unwrap().to_string_lossy().to_string();
            if e.metadata().map_or(true, |m| m.len() > max_size) {
                self.skipped += 1;
                continue;
            }
            if self.files.contains_key(&path) && paths.is_some_and(|paths| !paths.contains(&path)) {
                keep.insert(path);
                continue;
            }
            let Ok(s) = fs::read_to_string(p) else {
                self.skipped += 1;
                continue;
            };
            keep.insert(path.clone());
            let digest = format!("v3:{}", hash(&s));
            if self.files.get(&path).is_some_and(|f| f.digest == digest) {
                continue;
            }
            let cache = shard(root, &path);
            let f = if let Some(f) = fs::read(cache)
                .ok()
                .and_then(|b| zstd::decode_all(&b[..]).ok())
                .and_then(|b| serde_json::from_slice::<File>(&b).ok())
                .filter(|f| f.digest == digest && (ext != "rs" || f.rust_json_calls))
            {
                if paths.is_none() && !self.files.contains_key(&path) {
                    self.restored += 1;
                }
                f
            } else {
                let mut parser = Parser::new();
                if let Some(lang) = lang {
                    parser.set_language(&lang).unwrap();
                }
                let mut symbols = vec![Symbol {
                    name: e.file_name().to_string_lossy().into(),
                    kind: "file".into(),
                    line: 1,
                    end: s.lines().count(),
                    signature: String::new(),
                    ..Default::default()
                }];
                if ext != "proto"
                    && let Some(tree) = parser.parse(&s, None)
                {
                    visit(ext, tree.root_node(), &s, &mut symbols, 0, 0);
                }
                let f = File {
                    rust_json_calls: ext == "rs",
                    digest,
                    symbols,
                    routes: routes(&s),
                    vector: vec![],
                    encoder: e5(),
                };
                if let Err(e) = save(root, &path, &f) {
                    eprintln!("snapshot {path}: {e}")
                }
                f
            };
            let mut f = f;
            if f.encoder != encoder {
                f.reset_vectors()
            }
            self.insert(path.clone(), f);
            changed.push(path)
        }
        if !failed {
            let removed: Vec<_> = self
                .files
                .keys()
                .filter(|p| !keep.contains(*p))
                .cloned()
                .collect();
            for p in removed {
                self.remove(&p);
                let _ = fs::remove_file(shard(root, &p));
                changed.push(p)
            }
        }
        if !changed.is_empty() {
            crate::performance::invalidate();
        }
        changed
    }
    pub fn adjacent(&self, id: Id, mode: &str) -> Vec<(Id, bool, &'static str)> {
        let n = &self.nodes[&id];
        let path = n["file"].as_str().unwrap();
        let ids = &self.ids[path];
        let i = ids.iter().position(|v| *v == id).unwrap();
        let s = &self.files[path].symbols[i];
        let mut v = vec![];
        if mode != "impact" {
            for call in &s.calls {
                if let Some(m) = self.names.get(call) {
                    let local = m.iter().any(|b| self.nodes[b]["file"] == path);
                    for &b in m {
                        if local && self.nodes[&b]["file"] != path {
                            continue;
                        }
                        v.push((
                            b,
                            true,
                            if m.len() == 1 {
                                "calls"
                            } else {
                                "possible_call"
                            },
                        ))
                    }
                }
            }
        }
        if mode != "flow"
            && let Some(m) = self.callers.get(&s.name)
        {
            for &b in m {
                if self.nodes[&b]["file"] != path
                    && self.names[&s.name]
                        .iter()
                        .any(|a| self.nodes[a]["file"] == self.nodes[&b]["file"])
                {
                    continue;
                }
                v.push((
                    b,
                    false,
                    if self.names[&s.name].len() == 1 {
                        "calls"
                    } else {
                        "possible_call"
                    },
                ))
            }
        }
        if mode == "" {
            if i == 0 {
                v.extend(ids.iter().skip(1).map(|&b| (b, true, "contains")))
            } else {
                v.push((ids[0], false, "contains"))
            }
        }
        v.sort_by_key(|x| (x.2 == "possible_call", x.0));
        v
    }
}

#[test]
fn language_smoke() {
    for (ext, src) in [
        ("ts", "function probe(){hello()}"),
        ("tsx", "function probe(){hello()}"),
        ("js", "function probe(){hello()}"),
        ("py", "def probe():\n    hello()"),
        ("rs", "fn probe(){hello();}"),
        ("go", "package a\nfunc probe(){hello()}"),
        ("java", "class A{void probe(){hello();}}"),
        ("c", "void probe(){hello();}"),
        ("cpp", "void probe(){hello();}"),
        ("cs", "class A{void probe(){hello();}}"),
        ("php", "<?php function probe(){hello();}"),
        ("rb", "def probe\n hello()\nend"),
    ] {
        let mut p = Parser::new();
        p.set_language(&language(ext).unwrap()).unwrap();
        let tree = p.parse(src, None).unwrap();
        let mut symbols = vec![Symbol {
            name: "root".into(),
            kind: "file".into(),
            line: 1,
            end: 3,
            signature: String::new(),
            ..Default::default()
        }];
        visit(ext, tree.root_node(), src, &mut symbols, 0, 0);
        assert!(
            symbols
                .iter()
                .any(|s| s.name == "probe" && s.calls.contains("hello")),
            "{ext} {}",
            tree.root_node().to_sexp()
        );
    }
}

impl File {
    pub(crate) fn reset_vectors(&mut self) {
        self.vector.clear();
        for s in &mut self.symbols {
            s.embedding.clear();
        }
    }
}
impl Symbol {
    pub(crate) fn callable(&self) -> bool {
        self.kind.contains("function")
            || self.kind.contains("method")
            || self.kind == "constructor_declaration"
            || (self.kind == "variable_declarator"
                && (self.signature.contains("=>") || self.signature.contains("function")))
    }
}

#[test]
fn test_calls_belong_to_ast_declarations() {
    for (ext, src) in [
        ("rs", "#[test]\nfn plain(){probe();}"),
        ("rs", "#[test] fn from_json(){json!(probe(1));}"),
        ("rs", "#[tokio::test]\nasync fn async_case(){probe();}"),
        ("js", "describe('suite',()=>{it('works',()=>probe())})"),
        ("ts", "test('works',()=>probe())"),
        ("py", "def test_probe():\n    probe()"),
        (
            "py",
            "class Checks(unittest.TestCase):\n    def testProbe(self):\n        probe()",
        ),
        (
            "java",
            "class Checks { @Test public void works(){probe();} }",
        ),
        ("go", "package a\nfunc TestProbe(t *testing.T){probe()}"),
    ] {
        let mut parser = Parser::new();
        parser.set_language(&language(ext).unwrap()).unwrap();
        let tree = parser.parse(src, None).unwrap();
        let mut syms = vec![Symbol::default()];
        visit(ext, tree.root_node(), src, &mut syms, 0, 0);
        assert!(
            syms.iter().any(|s| s.test && s.calls.contains("probe")),
            "{ext} {}",
            tree.root_node().to_sexp()
        );
        assert!(!syms[0].calls.contains("probe"));
    }
}
