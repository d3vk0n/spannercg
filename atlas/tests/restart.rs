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
    let links = call(h, "api_links", json!({}));
    assert!(
        links.contains("orders.created")
            && links.contains("/api/orders")
            && links.contains("rpc:listorders"),
        "{links}"
    );
    assert!(call(h, "get_impact", json!({"q":"orders"})).contains("entry"));
    call(h, "remember_decision", json!({"text":"Keep V2 endpoints"}));
    sleep(Duration::from_millis(500));
    assert!(call(h, "get_architecture", json!({})).contains("\"embedded\":1"));
    drop(service);
    fs::write(a.join("other.rs"), "fn offline_edit() {}").unwrap();
    let service = start(h);
    let d = call(h, "get_architecture", json!({}));
    assert!(
        d.contains("Keep V2 endpoints")
            && d.contains("\"restored\":1")
            && d.contains("offline_edit"),
        "{d}"
    );
    let text = call(
        h,
        "get_task_context",
        json!({"q":"заказы","token_budget":80}),
    );
    let result: Value =
        serde_json::from_str(&call(h, "count_tokens", json!({"text":text}))).unwrap();
    assert!(result["tokens"].as_u64().unwrap() <= 80);
    fs::write(a.join("other.rs"), "fn live_edit() {}").unwrap();
    sleep(Duration::from_secs(2));
    assert!(call(h, "search_code", json!({"q":"live_edit"})).contains("live_edit"));
    fs::remove_file(a.join("other.rs")).unwrap();
    sleep(Duration::from_secs(2));
    assert_eq!(call(h, "search_code", json!({"q":"live_edit"})), "[]");
    drop(service);
    fs::remove_dir_all(h).unwrap()
}
