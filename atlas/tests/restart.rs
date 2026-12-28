#![cfg(unix)]
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::Duration,
};
struct Service(Child);
impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}
fn cmd(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_atlas-local"));
    c.env("ATLAS_HOME", home).env("ATLAS_PORT", "0");
    c
}
fn start(home: &Path) -> Service {
    let _ = fs::remove_file(home.join("atlas.sock"));
    let s = Service(cmd(home).spawn().unwrap());
    for _ in 0..100 {
        if home.join("atlas.sock").exists() {
            return s;
        }
        sleep(Duration::from_millis(50))
    }
    panic!("startup timeout")
}
fn call(home: &Path, name: &str, mut a: Value) -> String {
    a["root"] = json!(home.join("client"));
    let mut c = cmd(home)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        c.stdin.take().unwrap(),
        "{}",
        json!({"id":1,"method":"tools/call","params":{"name":name,"arguments":a}})
    )
    .unwrap();
    let line = BufReader::new(c.stdout.take().unwrap())
        .lines()
        .next()
        .unwrap()
        .unwrap();
    assert!(c.wait().unwrap().success());
    let r: Value = serde_json::from_str(&line).unwrap();
    assert_eq!(r["result"]["isError"], false, "{line}");
    r["result"]["content"][0]["text"].as_str().unwrap().into()
}
#[test]
fn persistence() {
    let home = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("atlas-test-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let h = &home;
    let models = PathBuf::from(std::env::var("HOME").unwrap()).join(".local/share/atlas/models");
    std::os::unix::fs::symlink(models, h.join("models")).unwrap();
    let a = h.join("client");
    let b = h.join("server");
    fs::create_dir(&a).unwrap();
    fs::create_dir(&b).unwrap();
    fs::write(
        h.join("projects.txt"),
        format!("{}\n{}\n", a.display(), b.display()),
    )
    .unwrap();
    fs::write(a.join("main.ts"),"function orders(){fetch('/api/orders');bus.publish('orders.created');client.ListOrders()} function entry(){orders()}").unwrap();
    fs::write(
        b.join("api.py"),
        "@app.get('/api/orders')\ndef orders():\n    bus.subscribe('orders.created')",
    )
    .unwrap();
    fs::write(
        b.join("api.proto"),
        "service A { rpc ListOrders(Query) returns (Response); }",
    )
    .unwrap();
    let service = start(h);
    let compact: Value = serde_json::from_str(&call(
        h,
        "search_code",
        json!({"q":"orders","format":"compact"}),
    ))
    .unwrap();
    assert_eq!(compact[0]["hits"][0][3], "orders");
    let full: Value = serde_json::from_str(&call(
        h,
        "get_task_context",
        json!({"q":"where is orders","format":"full","token_budget":4000}),
    ))
    .unwrap();
    assert!(full["source"].as_str().unwrap().contains("orders"));
    let short = call(h, "get_task_context", json!({"q":"where is orders"}));
    assert!(!short.contains("source") && short.contains("orders"));
    let suggest = || {
        serde_json::from_str::<Value>(&call(
            h,
            "get_task_context",
            json!({"q":"orders","session_id":"flow","token_budget":4000}),
        ))
        .unwrap()
    };
    let next = suggest()["next_symbol"].as_u64().unwrap();
    let linked = call(h, "get_symbol", json!({"id":next,"session_id":"flow"}));
    assert!(linked.contains("entry"));
    assert_ne!(suggest()["next_symbol"], next);
    let links = call(h, "api_links", json!({}));
    assert!(
        links.contains("orders.created")
            && links.contains("/api/orders")
            && links.contains("rpc:listorders"),
        "{links}"
    );
    assert!(call(h, "get_impact", json!({"q":"orders"})).contains("entry"));
    call(h, "remember_decision", json!({"text":"Keep V2 endpoints"}));
    // Wait for the persisted function vectors, not only the file summary.
    let shard = h
        .join("data")
        .join(
            blake3::hash(a.to_str().unwrap().as_bytes())
                .to_hex()
                .as_str(),
        )
        .join(format!("{}.zst", blake3::hash(b"main.ts").to_hex()));
    let mut ready = false;
    for _ in 0..100 {
        if let Ok(bytes) = fs::read(&shard) {
            let snapshot: Value =
                serde_json::from_slice(&zstd::decode_all(&bytes[..]).unwrap()).unwrap();
            let symbols = snapshot["symbols"].as_array().unwrap();
            if symbols.len() == 3
                && symbols[1..]
                    .iter()
                    .all(|s| s["embedding"].as_array().is_some_and(|v| !v.is_empty()))
            {
                assert_ne!(symbols[1]["embedding"], symbols[2]["embedding"]);
                ready = true;
                break;
            }
        }
        sleep(Duration::from_millis(50));
    }
    assert!(ready, "missing function vectors");
    assert!(call(h, "get_architecture", json!({})).contains("\"embedded\":1"));
    drop(service);
    fs::write(a.join("other.rs"), "fn offline_edit() {}\n#[test] fn checks_edit(){offline_edit();}\nfn getUserPermissions() {}").unwrap();
    let body = format!(
        "fn session_demo() {{\n{}\n}}",
        (0..32)
            .map(|i| format!("    work({i});"))
            .collect::<Vec<_>>()
            .join("\n")
    );
    fs::write(a.join("demo.rs"), &body).unwrap();
    let service = start(h);
    let read = |extra: Value| {
        let mut args = json!({"session_id":"alpha","q":"session_demo","token_budget":2000});
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::from_str::<Value>(&call(h, "get_symbol", args)).unwrap()
    };
    let first = read(json!({}));
    assert_eq!(first["source"], body);
    let rev = first["revision"].as_str().unwrap();
    let repeat = read(json!({"known_revision":rev}));
    assert_eq!(repeat["unchanged"], true);
    assert!(repeat.get("source").is_none());
    for extra in [
        json!({"known_revision":rev,"session_id":"beta"}),
        json!({"known_revision":rev,"force_source":true}),
        json!({"known_revision":rev,"format":"full"}),
        json!({}),
        json!({"known_revision":"stale"}),
    ] {
        assert_eq!(read(extra)["source"], body);
    }
    assert!(read(json!({"token_budget":70})).get("revision").is_none());
    let changed = body.replace("work(9);", "work(900);");
    fs::write(a.join("demo.rs"), &changed).unwrap();
    let patch = read(json!({"known_revision":rev}));
    assert_eq!(patch["base_revision"], rev, "{patch}");
    assert_eq!(patch["edits"][0]["line"], 11);
    assert_eq!(patch["edits"][0]["insert"][0], "    work(900);");
    assert_eq!(
        read(json!({"known_revision":patch["revision"],"reset_session":true}))["source"],
        changed
    );
    let d = call(h, "get_architecture", json!({}));
    assert!(
        d.contains("Keep V2 endpoints")
            && d.contains("\"restored\":1")
            && d.contains("offline_edit"),
        "{d}"
    );
    assert!(call(h, "find_tests", json!({"q":"offline_edit"})).contains("checks_edit"));
    let bundle: Value = serde_json::from_str(&call(
        h,
        "get_task_context",
        json!({"q":"offline_edit","explore":true,"token_budget":2000}),
    ))
    .unwrap();
    assert_eq!(bundle["primary"]["name"], "offline_edit", "{bundle}");
    assert_eq!(bundle["tests"][0]["name"], "checks_edit", "{bundle}");
    assert!(bundle["source"].as_str().unwrap().contains("offline_edit"));
    let tiny = call(
        h,
        "get_task_context",
        json!({"id":bundle["primary"]["id"],"explore":true,"token_budget":64}),
    );
    let size: Value = serde_json::from_str(&call(h, "count_tokens", json!({"text":tiny}))).unwrap();
    assert!(size["tokens"].as_u64().unwrap() <= 64);
    let hits: Value =
        serde_json::from_str(&call(h, "semantic_search", json!({"q":"user permissions"}))).unwrap();
    assert_eq!(hits[0]["name"], "getUserPermissions");
    let text = call(
        h,
        "get_task_context",
        json!({"q":"заказы","token_budget":80}),
    );
    let result: Value =
        serde_json::from_str(&call(h, "count_tokens", json!({"text":text}))).unwrap();
    assert!(result["tokens"].as_u64().unwrap() <= 80);
    assert!(call(h, "search_code", json!({"q":"offline_edit"})).contains("offline_edit"));
    fs::write(a.join("other.rs"), "fn live_edit() {}").unwrap();
    sleep(Duration::from_secs(2));
    assert!(call(h, "search_code", json!({"q":"live_edit"})).contains("live_edit"));
    assert!(!call(h, "search_code", json!({"q":"offline_edit"})).contains("offline_edit"));
    let metrics: Value =
        serde_json::from_slice(&fs::read(h.join("metrics.json")).unwrap()).unwrap();
    let symbols = &metrics["get_symbol"];
    let project = &symbols["projects"][a.to_str().unwrap()];
    assert!(project["reuse_tokens"].as_u64().unwrap() > 0);
    assert_eq!(project["reuse_tokens"], symbols["reuse_tokens"]);
    assert!(project["baseline_tokens"].as_u64() > project["result_tokens"].as_u64());
    fs::remove_file(a.join("other.rs")).unwrap();
    sleep(Duration::from_secs(2));
    assert_eq!(call(h, "search_code", json!({"q":"live_edit"})), "[]");
    drop(service);
    fs::remove_dir_all(h).unwrap()
}

#[test]
fn explore_sends_all_direct_refs_within_budget() {
    let home = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("atlas-fan-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let models = PathBuf::from(std::env::var("HOME").unwrap()).join(".local/share/atlas/models");
    std::os::unix::fs::symlink(models, home.join("models")).unwrap();
    let root = home.join("client");
    fs::create_dir(&root).unwrap();
    fs::write(home.join("projects.txt"), format!("{}\n", root.display())).unwrap();
    fs::write(
        root.join("fan.rs"),
        format!(
            "fn fan_target() {{}}\n{}",
            (0..10)
                .map(|i| format!("fn fan_caller{i}() {{ fan_target() }}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    )
    .unwrap();
    let service = start(&home);
    let fan: Value = serde_json::from_str(&call(
        &home,
        "get_task_context",
        json!({"q":"fan_target","explore":true,"depth":1,"token_budget":4000}),
    ))
    .unwrap();
    assert_eq!(fan["callers"].as_array().unwrap().len(), 10, "{fan}");
    assert_eq!(fan["graph_limited"], false, "{fan}");
    assert!(fan.get("truncated").is_none(), "{fan}");
    drop(service);
    fs::remove_dir_all(home).unwrap()
}
