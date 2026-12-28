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
    let service = Service(cmd(home).spawn().unwrap());
    for _ in 0..200 {
        if home.join("atlas.sock").exists() {
            return service;
        }
        sleep(Duration::from_millis(50));
    }
    panic!("startup timeout")
}

fn call_result(home: &Path, name: &str, mut args: Value) -> (bool, String) {
    args["root"] = json!(home.join("client"));
    let mut child = cmd(home)
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        json!({"id":1,"method":"tools/call","params":{"name":name,"arguments":args}})
    )
    .unwrap();
    let line = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .next()
        .unwrap()
        .unwrap();
    assert!(child.wait().unwrap().success());
    let response: Value = serde_json::from_str(&line).unwrap();
    (
        response["result"]["isError"].as_bool().unwrap(),
        response["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .to_owned(),
    )
}

fn call_text(home: &Path, name: &str, args: Value) -> String {
    let (error, text) = call_result(home, name, args);
    assert!(!error, "{name}: {text}");
    text
}

fn call_error(home: &Path, name: &str, args: Value) -> String {
    let (error, text) = call_result(home, name, args);
    assert!(error, "{name} unexpectedly succeeded: {text}");
    text
}

fn call(home: &Path, name: &str, args: Value) -> Value {
    let text = call_text(home, name, args);
    serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("{name} did not return JSON: {e}: {text}"))
}

fn wait_metrics(home: &Path, key: &str) -> Value {
    for _ in 0..80 {
        if let Ok(bytes) = fs::read(home.join("metrics.json"))
            && let Ok(metrics) = serde_json::from_slice::<Value>(&bytes)
            && metrics.get(key).is_some_and(Value::is_object)
        {
            return metrics;
        }
        sleep(Duration::from_millis(50));
    }
    panic!("metric {key} was not persisted")
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .current_dir(root)
        .args(args)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[test]
fn workflow_survives_roles_and_handoff() {
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("atlas-orchestration-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let home = base.join("home");
    let client = home.join("client");
    fs::create_dir_all(&client).unwrap();
    let models = PathBuf::from(std::env::var("HOME").unwrap()).join(".local/share/atlas/models");
    std::os::unix::fs::symlink(models, home.join("models")).unwrap();
    fs::write(home.join("projects.txt"), format!("{}\n", client.display())).unwrap();
    git(&client, &["init", "-q"]);
    fs::write(
        client.join("greeting.ts"),
        "export function greeting(name: string) { return 'Hello ' + name }\n",
    )
    .unwrap();
    git(&client, &["add", "."]);
    git(
        &client,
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
    );
    fs::write(
        client.join("greeting.ts"),
        "export function greeting(name: string) { return 'Hello, ' + name + '!' }\n",
    )
    .unwrap();
    let _service = start(&home);

    let started_text = call_text(
        &home,
        "atlas_orchestrate",
        json!({
            "task":"Make the greeting punctuation consistent",
            "title":"Fix greeting",
            "acceptance":"greeting returns a punctuated greeting and the fixture test passes",
            "size":"small",
            "budget":1600
        }),
    );
    let tok = tokenizers::Tokenizer::from_file(home.join("models/deepseek.json")).unwrap();
    assert!(
        tok.encode(started_text.as_str(), false).unwrap().len() <= 1600,
        "context exceeded the requested budget"
    );
    let started: Value = serde_json::from_str(&started_text).unwrap();
    let workflow = started["workflow"].as_str().unwrap().to_owned();
    assert_eq!(workflow.len(), 16);
    assert_eq!(started["reused"], false);
    assert_eq!(started["state"], "active");
    assert_eq!(started["step"]["role"], "developer");
    assert_eq!(started["action"], "start");
    assert_eq!(started["plan"].as_array().unwrap().len(), 1);
    assert!(started.get("primary").is_some());
    let metrics = wait_metrics(&home, "atlas_orchestrate");
    assert_eq!(metrics["atlas_orchestrate"]["calls"], 1);
    assert!(metrics["atlas_orchestrate"]["tokens"].as_u64().unwrap() > 0);
    assert!(
        metrics.get("get_task_context").is_none(),
        "internal context reads must stay inside the orchestration call"
    );

    let again = call(
        &home,
        "atlas_orchestrate",
        json!({
            "task":"Make the greeting punctuation consistent",
            "title":"Fix greeting",
            "acceptance":"greeting returns a punctuated greeting and the fixture test passes",
            "size":"small"
        }),
    );
    assert_eq!(again["workflow"], workflow);
    assert_eq!(again["reused"], true);

    let task = started["step"]["task"].as_str().unwrap().to_owned();
    let revision = started["step"]["revision"].as_u64().unwrap();
    let running = call(
        &home,
        "atlas_report",
        json!({
            "workflow":workflow,"task":task,"action":"start","revision":revision,"owner":"Tester",
            "title":"Fix greeting (refined)",
            "acceptance":"Refined acceptance: punctual greeting and fixture test"
        }),
    );
    assert_eq!(running["step"]["state"], "running");
    assert_eq!(running["action"], "work");
    assert_eq!(running["goal"], "Fix greeting (refined)");
    assert_eq!(
        running["acceptance"],
        "Refined acceptance: punctual greeting and fixture test"
    );
    let revision = running["step"]["revision"].as_u64().unwrap();
    let out_of_contract = call_error(
        &home,
        "atlas_report",
        json!({"workflow":workflow,"task":task,"action":"create","revision":revision,"owner":"Tester","evidence":"invalid"}),
    );
    assert!(
        out_of_contract.contains("Expected action"),
        "{out_of_contract}"
    );
    let tight_text = call_text(
        &home,
        "atlas_next",
        json!({"workflow":workflow,"budget":512}),
    );
    assert!(
        tok.encode(tight_text.as_str(), false).unwrap().len() <= 512,
        "compact follow-up exceeded the requested budget"
    );
    let tight: Value = serde_json::from_str(&tight_text).unwrap();
    assert_eq!(tight["workflow"], workflow);
    assert_eq!(tight["step"]["task"], task);
    assert_eq!(tight["action"], "work");
    assert_eq!(tight["step"]["revision"], revision);

    let verification = call(
        &home,
        "atlas_verify",
        json!({"workflow":workflow,"task":task,"budget":1400}),
    );
    assert_eq!(verification["tests_executed"], false);
    assert_eq!(verification["ok"], true, "{verification}");
    assert!(
        verification["changed"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    );

    let passed = call(
        &home,
        "atlas_report",
        json!({
            "workflow":workflow,"task":task,"action":"pass","revision":revision,
            "owner":"Tester","model":"fixture-model",
            "evidence":"Changed only the greeting body; ran the fixture test successfully."
        }),
    );
    assert_eq!(passed["step"]["role"], "qa");
    assert_eq!(passed["action"], "start");
    let revision = passed["step"]["revision"].as_u64().unwrap();

    let qa = call(
        &home,
        "atlas_report",
        json!({"workflow":workflow,"task":task,"action":"start","revision":revision,"owner":"Tester","model":"fixture-model"}),
    );
    let revision = qa["step"]["revision"].as_u64().unwrap();
    let reworked = call(
        &home,
        "atlas_report",
        json!({
            "workflow":workflow,"task":task,"action":"rework","revision":revision,
            "owner":"Tester","model":"fixture-model","evidence":"Add a direct assertion for missing punctuation."
        }),
    );
    assert_eq!(reworked["step"]["role"], "developer");
    let revision = reworked["step"]["revision"].as_u64().unwrap();
    let restarted = call(
        &home,
        "atlas_report",
        json!({"workflow":workflow,"task":task,"action":"start","revision":revision,"owner":"Tester"}),
    );
    assert_eq!(restarted["step"]["state"], "running");
    let revision = restarted["step"]["revision"].as_u64().unwrap();
    let after_rework = call(
        &home,
        "atlas_verify",
        json!({"workflow":workflow,"task":task,"budget":1200}),
    );
    assert_eq!(after_rework["ok"], true);
    assert!(
        !after_rework["issues"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["code"] == "last_review_failed")
    );
    let developer_done = call(
        &home,
        "atlas_report",
        json!({
            "workflow":workflow,"task":task,"action":"pass","revision":revision,
            "owner":"Tester","model":"fixture-model",
            "evidence":"Added the punctuation assertion and ran the fixture test successfully."
        }),
    );
    assert_eq!(developer_done["step"]["role"], "qa");
    let revision = developer_done["step"]["revision"].as_u64().unwrap();
    let qa_again = call(
        &home,
        "atlas_report",
        json!({"workflow":workflow,"task":task,"action":"start","revision":revision,"owner":"Tester","model":"fixture-model"}),
    );
    let revision = qa_again["step"]["revision"].as_u64().unwrap();
    let qa_done = call(
        &home,
        "atlas_report",
        json!({
            "workflow":workflow,"task":task,"action":"pass","revision":revision,
            "owner":"Tester","model":"fixture-model",
            "evidence":"Reviewed the diff, ran the fixture test successfully and checked acceptance."
        }),
    );
    assert_eq!(qa_done["state"], "done");
    assert!(qa_done["step"].is_null());

    let next = call(&home, "atlas_next", json!({"workflow":workflow}));
    assert_eq!(next["state"], "done");
    assert_eq!(next["action"], "done");
    let done_tight = call(
        &home,
        "atlas_next",
        json!({"workflow":workflow,"budget":512}),
    );
    assert_eq!(done_tight["workflow"], workflow);
    assert_eq!(done_tight["state"], "done");
    assert_eq!(done_tight["action"], "done");
    assert!(done_tight["step"].is_null());

    let resumed = call(
        &home,
        "atlas_resume",
        json!({"workflow":workflow,"budget":2200}),
    );
    assert_eq!(
        resumed["requirement"],
        "Make the greeting punctuation consistent"
    );
    assert_eq!(resumed["state"], "done");
    assert!(resumed["history"].as_array().is_some_and(|v| !v.is_empty()));
    assert!(resumed["models"].as_array().is_some_and(|v| !v.is_empty()));

    let routed = call(
        &home,
        "team_task",
        json!({"action":"create","size":"small","title":"Routed fix","acceptance":"The routed fixture passes"}),
    );
    let adopted = call(
        &home,
        "atlas_orchestrate",
        json!({
            "task":"Continue the routed fixture fix in a shared workflow",
            "title":"Continue routed fix",
            "card":routed["task"],
            "budget":1200
        }),
    );
    assert_eq!(adopted["attached"], true);
    assert_eq!(adopted["created"], 0);
    assert_eq!(adopted["step"]["task"], routed["task"]);
    assert_eq!(adopted["step"]["role"], "developer");
    let adopted_again = call(
        &home,
        "atlas_orchestrate",
        json!({"task":"Another wording","card":routed["task"]}),
    );
    assert_eq!(adopted_again["workflow"], adopted["workflow"]);
    assert_eq!(adopted_again["reused"], true);
    let latest = call(&home, "atlas_next", json!({}));
    assert_eq!(latest["workflow"], adopted["workflow"]);
    let metrics = wait_metrics(&home, "team_task");
    assert!(metrics["team_task"]["calls"].as_u64().unwrap() >= 1);
}

#[test]
fn planned_cards_keep_dependencies_and_rollback_on_bad_plan() {
    let base = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("atlas-orchestration-plan-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    let home = base.join("home");
    let client = home.join("client");
    fs::create_dir_all(&client).unwrap();
    let models = PathBuf::from(std::env::var("HOME").unwrap()).join(".local/share/atlas/models");
    std::os::unix::fs::symlink(models, home.join("models")).unwrap();
    fs::write(home.join("projects.txt"), format!("{}\n", client.display())).unwrap();
    git(&client, &["init", "-q"]);
    fs::write(
        client.join("main.ts"),
        "export function run() { return 1 }\n",
    )
    .unwrap();
    git(&client, &["add", "."]);
    git(
        &client,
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
    );
    let _service = start(&home);
    let invalid = call_error(
        &home,
        "atlas_orchestrate",
        json!({
            "task":"Reject an invalid plan",
            "mode":"plan",
            "plan":[
                {"key":"a","title":"A","depends":["b"]},
                {"key":"b","title":"B","depends":["a"]}
            ]
        }),
    );
    assert!(invalid.contains("cycle"), "{invalid}");
    let not_created = call_error(&home, "atlas_next", json!({}));
    assert!(not_created.contains("No Atlas workflows"), "{not_created}");
    let started = call(
        &home,
        "atlas_orchestrate",
        json!({
            "task":"Add validation around run",
            "mode":"plan",
            "plan":[
                {"key":"api","title":"Add validation","acceptance":"Invalid values are rejected"},
                {"key":"tests","title":"Test validation","acceptance":"The validation test passes","depends":["api"]}
            ]
        }),
    );
    let plan = started["plan"].as_array().unwrap();
    assert_eq!(plan.len(), 2);
    assert_eq!(started["step"]["task"], plan[0]["task"]);
    assert_eq!(plan[1]["state"], "waiting");
    assert_eq!(plan[1]["depends"][0], plan[0]["task"]);

    let long_task = "A ".repeat(1800);
    let long_text = call_text(
        &home,
        "atlas_orchestrate",
        json!({
            "task":long_task,
            "title":"Long context fixture",
            "budget":512
        }),
    );
    let long: Value = serde_json::from_str(&long_text).unwrap();
    assert_eq!(long["truncated"], true, "{long}");
    let metrics = wait_metrics(&home, "atlas_orchestrate");
    assert!(
        metrics["atlas_orchestrate"]["trimmed"].as_u64().unwrap() > 0,
        "trimming must be visible in Statistics: {metrics}"
    );
}

#[test]
fn evicted_closed_cards_do_not_block_resume() {
    let base = std::env::temp_dir().canonicalize().unwrap().join(format!(
        "atlas-orchestration-evicted-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&base);
    let home = base.join("home");
    let client = home.join("client");
    fs::create_dir_all(&client).unwrap();
    let models = PathBuf::from(std::env::var("HOME").unwrap()).join(".local/share/atlas/models");
    std::os::unix::fs::symlink(models, home.join("models")).unwrap();
    fs::write(home.join("projects.txt"), format!("{}\n", client.display())).unwrap();
    git(&client, &["init", "-q"]);
    fs::write(
        client.join("main.ts"),
        "export function run() { return 1 }\n",
    )
    .unwrap();
    let service = start(&home);
    let started = call(
        &home,
        "atlas_orchestrate",
        json!({"task":"Temporary fixture task","title":"Temporary fixture","size":"small"}),
    );
    let workflow = started["workflow"].as_str().unwrap().to_owned();
    let next = call(
        &home,
        "atlas_report",
        json!({
            "workflow":workflow,"task":started["step"]["task"],"action":"start",
            "revision":started["step"]["revision"],"owner":"Tester"
        }),
    );
    let task = next["step"]["task"].as_str().unwrap().to_owned();
    let done = call(
        &home,
        "atlas_report",
        json!({
            "workflow":workflow,"task":task,"action":"cancel",
            "revision":next["step"]["revision"],"evidence":"Fixture cleanup"
        }),
    );
    assert_eq!(done["state"], "done");
    drop(service);

    let data = fs::read_dir(home.join("data"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(data.join("team.json"), "[]").unwrap();
    let _service = start(&home);

    let resumed = call(
        &home,
        "atlas_next",
        json!({"workflow":workflow,"budget":512}),
    );
    assert_eq!(resumed["workflow"], workflow);
    assert_eq!(resumed["state"], "done");
    assert!(resumed["step"].is_null());
    assert!(
        resumed["plan"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["missing"] == true)
    );

    let latest = call(&home, "atlas_resume", json!({"budget":1200}));
    assert_eq!(latest["workflow"], workflow);
    assert_eq!(latest["state"], "done");
}

#[test]
fn codex_preloads_and_recalls_without_team() {
    let home = std::env::temp_dir()
        .canonicalize()
        .unwrap()
        .join(format!("atlas-codex-{}", std::process::id()));
    let client = home.join("client");
    fs::create_dir_all(&client).unwrap();
    let models = PathBuf::from(std::env::var("HOME").unwrap()).join(".local/share/atlas/models");
    std::os::unix::fs::symlink(models, home.join("models")).unwrap();
    fs::write(home.join("projects.txt"), format!("{}\n", client.display())).unwrap();
    fs::write(home.join("settings.json"), r#"{"team":false}"#).unwrap();
    git(&client, &["init", "-q"]);
    fs::write(
        client.join("greeting.ts"),
        "export function greeting() { return 'private body' }",
    )
    .unwrap();
    let service = start(&home);
    let submit = |session: &str, prompt: &str| {
        let mut child = cmd(&home)
            .args(["prompt-hook", "codex"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        writeln!(child.stdin.take().unwrap(),"{}",json!({"hook_event_name":"UserPromptSubmit","cwd":client,"session_id":session,"prompt":prompt})).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        if out.stdout.is_empty() {
            return String::new();
        }
        let reply: Value = serde_json::from_slice(&out.stdout).unwrap();
        reply["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let note = submit("a", "Fix callers of greeting");
    assert!(note.contains("greeting.ts"), "{note}");
    assert!(!note.contains("private body") && !note.contains("team_task"));
    assert!(submit("b", "continue").is_empty());
    assert!(submit("a", "продолжай").ends_with(&note));
    drop(service);
    fs::remove_dir_all(home).unwrap();
}
