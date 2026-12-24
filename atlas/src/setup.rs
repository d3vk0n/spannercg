use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};
type R<T = ()> = Result<T, String>;
pub const LIB: &str = if cfg!(windows) {
    "models/onnxruntime.dll"
} else if cfg!(target_os = "macos") {
    "models/ort.dylib"
} else {
    "models/libonnxruntime.so"
};
pub fn home() -> PathBuf {
    PathBuf::from(env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap())
}
pub fn exe() -> PathBuf {
    env::current_dir().unwrap().join(if cfg!(windows) {
        "atlas-local.exe"
    } else {
        "atlas-local"
    })
}
pub fn run(c: &mut Command) -> R {
    let output = c.output().map_err(|e| format!("{c:?}: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{c:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        ))
    }
}
fn digest(p: &Path) -> R<String> {
    let mut f = fs::File::open(p).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut b = [0; 65536];
    loop {
        let n = f.read(&mut b).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&b[..n])
    }
    Ok(format!("{:x}", h.finalize()))
}
fn fetch(file: &str, url: &str) -> R {
    let expected = include_str!("../assets.sha256")
        .lines()
        .find(|l| l.ends_with(&format!("  {file}")))
        .ok_or_else(|| format!("Unsupported asset {file}"))?
        .split_whitespace()
        .next()
        .unwrap();
    let p = Path::new(file);
    if digest(p).as_deref() == Ok(expected) {
        return Ok(());
    }
    let tmp = PathBuf::from(format!("{file}.part-{}", std::process::id()));
    eprintln!("Downloading {file}…");
    run(Command::new("curl")
        .args([
            "-q",
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--max-time",
            "600",
            "--retry",
            "2",
            url,
            "-o",
        ])
        .arg(&tmp))?;
    if digest(&tmp)? != expected {
        let _ = fs::remove_file(tmp);
        return Err(format!("SHA-256 mismatch: {file}"));
    }
    fs::rename(tmp, p).map_err(|e| e.to_string())
}
pub fn models(name: &str) -> R {
    fs::create_dir_all("models").map_err(|e| e.to_string())?;
    if name == crate::catalog::HYBRID {
        for m in crate::catalog::parts(name)? {
            models(m.id)?;
        }
        return Ok(());
    }
    let m = crate::catalog::get(name)?;
    let base = format!("https://huggingface.co/{}/resolve/{}", m.repo, m.revision);
    fetch(m.weights, &format!("{base}/onnx/model_quantized.onnx"))?;
    let token_base = if name == "e5" {
        "https://huggingface.co/intfloat/multilingual-e5-small/resolve/main"
    } else {
        &base
    };
    fetch(m.tokenizer, &format!("{token_base}/tokenizer.json"))?;
    Ok(())
}
fn runtime() -> R {
    let platform = match (env::consts::OS, env::consts::ARCH) {
        ("macos", "aarch64") => "osx-arm64",
        ("macos", "x86_64") => "osx-x86_64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-aarch64",
        ("windows", "x86_64") => "win-x64",
        ("windows", "aarch64") => "win-arm64",
        _ => return Err("Unsupported platform".into()),
    };
    if Path::new(LIB).exists()
        && fs::read_to_string("models/runtime.sha256").ok().as_deref()
            == Some(&digest(Path::new(LIB))?)
    {
        return Ok(());
    }
    let base = format!("onnxruntime-{platform}-1.22.0");
    let file = format!("{base}.{}", if cfg!(windows) { "zip" } else { "tgz" });
    fetch(
        &file,
        &format!("https://github.com/microsoft/onnxruntime/releases/download/v1.22.0/{file}"),
    )?;
    let lib = if cfg!(windows) {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.1.22.0.dylib"
    } else {
        "libonnxruntime.so.1.22.0"
    };
    let r = run(Command::new("tar").args([
        "-xf",
        &file,
        &format!("{base}/lib/{lib}"),
        &format!("{base}/LICENSE"),
    ]));
    r?;
    fs::copy(format!("{base}/LICENSE"), "models/ONNX-LICENSE").map_err(|e| e.to_string())?;
    fs::rename(format!("{base}/lib/{lib}"), LIB).map_err(|e| e.to_string())?;
    fs::write("models/runtime.sha256", digest(Path::new(LIB))?).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(file);
    Ok(())
}
pub fn assets() -> R {
    models("e5")?;
    fetch(
        "models/deepseek.json",
        "https://huggingface.co/deepseek-ai/DeepSeek-V3.2/resolve/main/tokenizer.json",
    )?;
    let selected = crate::model::selected();
    if selected != "e5" {
        models(&selected)?;
    }
    runtime()
}
pub fn dsh() -> PathBuf {
    env::var_os("DSH_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".dsh"))
}
fn patch() -> PathBuf {
    dsh().join("cordis.patch.yml")
}
fn marked() -> String {
    format!(
        "# BEGIN atlas-local\n- insert:\n    - id: mcp-atlas\n      name: '@deepseek-ai/dsh-mcp-client'\n      config:\n        serverName: atlas\n        transport: stdio\n        command: {}\n        args: ['mcp']\n# END atlas-local\n",
        json!(exe())
    )
}
fn file(p: &Path) -> R<String> {
    match fs::read_to_string(p) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e.to_string()),
    }
}
fn save(p: &Path, s: &str) -> R {
    if p.exists() {
        fs::copy(p, p.with_extension("atlas.bak")).map_err(|e| e.to_string())?;
    }
    crate::index::atomic(p, s.as_bytes()).map_err(|e| e.to_string())
}
pub fn agents() -> Value {
    let mut v = json!({});
    for (k, dir) in [
        ("dsh", dsh()),
        ("codex", home().join(".codex")),
        ("claude", home().join(".claude")),
        ("cursor", home().join(".cursor")),
    ] {
        let configured = if k == "dsh" {
            file(&patch())
                .unwrap_or_default()
                .contains("serverName: atlas")
        } else {
            Path::new(&format!(".agent-{k}")).exists()
        };
        v[k] = json!({"detected":dir.is_dir(),"configured":configured})
    }
    v
}
pub fn agent(name: &str, enable: bool) -> R {
    match name {
        "codex" | "cursor" | "claude" => {
            let dir = home().join(format!(".{name}"));
            let rules = match name {
                "codex" => Some("AGENTS.md"),
                "claude" => Some("CLAUDE.md"),
                _ => None,
            };
            crate::skills::connect(&dir, rules, enable, || configure_agent(name, enable))
        }
        "dsh" => configure_agent(name, enable),
        _ => Err("Unknown agent".into()),
    }
}
fn configure_agent(name: &str, enable: bool) -> R {
    let bin = if exe().is_file() {
        exe()
    } else {
        env::current_exe().map_err(|e| e.to_string())?
    };
    match name {
        "dsh" => {
            let mut text = file(&patch())?;
            let legacy = format!(
                "- insert:\n    - id: mcp-atlas\n      name: '@deepseek-ai/dsh-mcp-client'\n      config:\n        serverName: atlas\n        transport: stdio\n        command: {}\n        args: ['mcp']\n",
                bin.display()
            );
            text = text.replace(&marked(), "").replace(&legacy, "");
            if text.contains("serverName: atlas") || text.contains("id: mcp-atlas") {
                return Err("Existing external Atlas configuration. Left unchanged.".into());
            }
            if text.trim() == "[]" {
                text.clear()
            }
            if enable {
                if !text.is_empty() && !text.ends_with('\n') {
                    text.push('\n')
                }
                text.push_str(&marked())
            }
            if text.trim().is_empty() {
                text = "[]\n".into()
            }
            save(&patch(), &text)?;
            if !enable || !Path::new(".agent-dsh").exists() {
                crate::skills::defaults(enable)?;
            }
        }
        "cursor" => {
            let p = home().join(".cursor/mcp.json");
            let raw = file(&p)?;
            let mut v: Value = if raw.trim().is_empty() {
                json!({"mcpServers":{}})
            } else {
                serde_json::from_str(&raw).map_err(|e| e.to_string())?
            };
            if !v.is_object() {
                return Err("Invalid Cursor config".into());
            }
            if v["mcpServers"].is_null() {
                v["mcpServers"] = json!({})
            }
            let m = v["mcpServers"]
                .as_object_mut()
                .ok_or("Invalid mcpServers")?;
            let spec = json!({"command":bin,"args":["mcp"]});
            if m.get("atlas").is_some_and(|x| x != &spec) {
                return Err("Atlas already configured externally".into());
            }
            if enable {
                m.insert("atlas".into(), spec);
            } else {
                m.remove("atlas");
            }
            save(&p, &serde_json::to_string_pretty(&v).unwrap())?;
        }
        "codex" | "claude" => {
            let mut c = Command::new(name);
            c.arg("mcp");
            if enable {
                if Command::new(name)
                    .args(["mcp", "get", "atlas"])
                    .output()
                    .is_ok_and(|o| o.status.success())
                {
                    return Err("Atlas already configured".into());
                }
                c.arg("add");
                if name == "claude" {
                    c.args(["--scope", "user"]);
                }
                c.args(["atlas", "--"]).arg(bin).arg("mcp");
            } else {
                if !Path::new(&format!(".agent-{name}")).exists() {
                    return Err("Unmanaged integration".into());
                }
                c.arg("remove");
                if name == "claude" {
                    c.args(["--scope", "user"]);
                }
                c.arg("atlas");
            }
            run(&mut c)?
        }
        _ => return Err("Unknown agent".into()),
    }
    let marker = format!(".agent-{name}");
    if enable {
        fs::write(marker, "managed").map_err(|e| e.to_string())?
    } else {
        let _ = fs::remove_file(marker);
    }
    Ok(())
}
fn service(enable: bool) -> R {
    let bin = exe();
    let dir = env::current_dir().unwrap();
    if env::var_os("ATLAS_PORTABLE").is_some() {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let uid = Command::new("id").arg("-u").output().unwrap();
        let gui = format!("gui/{}", String::from_utf8_lossy(&uid.stdout).trim());
        let plist = home().join("Library/LaunchAgents/local.atlas.graph.plist");
        let _ =
            run(Command::new("launchctl").args(["bootout", &format!("{gui}/local.atlas.graph")]));
        if !enable {
            let _ = fs::remove_file(plist);
            return Ok(());
        }
        let esc = |p: &Path| {
            p.to_string_lossy()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        let path = env::var("PATH")
            .unwrap_or_default()
            .split(':')
            .filter(|p| p.starts_with('/') && !p.contains("node_modules") && !p.contains("/tmp/"))
            .collect::<Vec<_>>()
            .join(":");
        let text = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict><key>Label</key><string>local.atlas.graph</string>
<key>ProgramArguments</key><array><string>{}</string><string>serve</string></array>
<key>WorkingDirectory</key><string>{}</string>
<key>EnvironmentVariables</key><dict><key>PATH</key><string>{}</string></dict>
<key>KeepAlive</key><true/><key>StandardErrorPath</key><string>{}/atlas.log</string></dict></plist>"#,
            esc(&bin),
            esc(&dir),
            esc(Path::new(&path)),
            esc(&dir)
        );
        crate::index::atomic(&plist, text.as_bytes()).map_err(|e| e.to_string())?;
        for _ in 0..10 {
            if run(Command::new("launchctl")
                .args(["bootstrap", &gui])
                .arg(&plist))
            .is_ok()
            {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(400))
        }
        return Err("launchctl bootstrap failed".into());
    }
    #[cfg(target_os = "linux")]
    {
        let p = home().join(".config/systemd/user/atlas-local.service");
        if !enable {
            run(Command::new("systemctl").args([
                "--user",
                "disable",
                "--now",
                "atlas-local.service",
            ]))?;
            let _ = fs::remove_file(p);
            return Ok(());
        }
        let s = format!(
            "[Unit]\nDescription=Atlas Code Graph\n[Service]\nExecStart=\"{}\" serve\nRestart=on-failure\n[Install]\nWantedBy=default.target\n",
            bin.display()
        );
        crate::index::atomic(&p, s.as_bytes()).map_err(|e| e.to_string())?;
        run(Command::new("systemctl").args(["--user", "daemon-reload"]))?;
        run(Command::new("systemctl").args(["--user", "enable", "atlas-local.service"]))?;
        run(Command::new("systemctl").args(["--user", "restart", "atlas-local.service"]))
    }
    #[cfg(windows)]
    {
        let _ = run(Command::new("schtasks").args(["/End", "/TN", "AtlasLocalGraph"]));
        if !enable {
            return run(Command::new("schtasks").args(["/Delete", "/TN", "AtlasLocalGraph", "/F"]));
        }
        run(Command::new("schtasks").args([
            "/Create",
            "/SC",
            "ONLOGON",
            "/TN",
            "AtlasLocalGraph",
            "/TR",
            &format!("\"{}\" serve", bin.display()),
            "/F",
            "/RL",
            "LIMITED",
        ]))?;
        run(Command::new("schtasks").args(["/Run", "/TN", "AtlasLocalGraph"]))
    }
}
fn local(route: &str, body: Option<Value>) -> R<Value> {
    let addr = format!(
        "http://127.0.0.1:{}",
        env::var("ATLAS_PORT").unwrap_or("17843".into())
    );
    let mut c = Command::new("curl");
    c.args(["-q", "--noproxy", "*", "-fsS", "--max-time", "60"]);
    if let Some(b) = body {
        c.args([
            "-H",
            "X-Atlas: manage",
            "-H",
            &format!("Origin: {addr}"),
            "--data-raw",
            &b.to_string(),
        ]);
    }
    let out = c
        .arg(format!("{addr}/{route}"))
        .output()
        .map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_slice(&out.stdout)
        .map_err(|_| "Service unavailable. Run atlas doctor.")?;
    if let Some(e) = v["error"].as_str() {
        return Err(e.into());
    }
    Ok(v)
}
pub fn cli(args: &[String], cwd: &Path) -> R {
    let cmd = args.get(1).map(String::as_str).unwrap_or("help");
    let dry = env::var_os("ATLAS_PORTABLE").is_some();
    match cmd {
        "team" => {
            let mut args: Value = serde_json::from_reader(std::io::stdin().take(16384))
                .map_err(|_| "Expected team_task JSON on stdin")?;
            let values = args.as_object_mut().ok_or("Expected a JSON object")?;
            let root = crate::context::project(cwd.to_str().ok_or("Invalid path")?)
                .ok_or("Run in a Git checkout")?;
            if values.get("root").is_some_and(|r| r != &root) {
                return Err("Project root mismatch".into());
            }
            values.insert("root".into(), json!(root));
            let m = json!({"id":1,"jsonrpc":"2.0","method":"tools/call","params":{"name":"team_task","arguments":args}});
            let response =
                crate::mcp::exchange("atlas.sock", &m.to_string(), 5).map_err(|e| e.to_string())?;
            let reply: Value =
                serde_json::from_str(&response).map_err(|_| "Invalid service reply")?;
            let result = &reply["result"];
            let text = result["content"][0]["text"]
                .as_str()
                .ok_or("No team_task response")?;
            if result["isError"] != false {
                return Err(text.into());
            }
            println!("{text}");
        }
        "install" | "update" => {
            if env::var_os("ATLAS_HOME").is_some() && !dry {
                return Err("Use ATLAS_PORTABLE=1 with custom ATLAS_HOME".into());
            }
            assets()?;
            let current = env::current_exe().unwrap();
            if current != exe() {
                let tmp = Path::new("new-atlas");
                fs::copy(current, tmp).map_err(|e| e.to_string())?;
                #[cfg(windows)]
                if exe().exists() {
                    let _ = run(Command::new("schtasks").args(["/End", "/TN", "AtlasLocalGraph"]));
                    fs::rename(exe(), "atlas-previous.exe").map_err(|e| e.to_string())?;
                }
                fs::rename(tmp, exe()).map_err(|e| e.to_string())?;
            }
            fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open("projects.txt")
                .map_err(|e| e.to_string())?;
            if !dry {
                let link = home().join(".local/bin/atlas");
                fs::create_dir_all(link.parent().unwrap()).map_err(|e| e.to_string())?;
                #[cfg(unix)]
                if !link.exists() {
                    std::os::unix::fs::symlink(exe(), link).map_err(|e| e.to_string())?;
                }
            }
            if !args.iter().any(|s| s == "--no-dsh")
                && (cmd == "install" || Path::new(".agent-dsh").exists())
            {
                agent("dsh", true)?;
            }
            if cmd == "install" && !args.iter().any(|a| a == "--no-dsh") {
                crate::skills::defaults(true)?;
            }
            if cmd == "update" && crate::skills::status()["atlas-code"] == true {
                crate::skills::set("atlas-code", true)?;
            }
            if cmd == "update" && !dry {
                for name in ["codex", "claude"] {
                    if Path::new(&format!(".agent-{name}")).exists()
                        && let Err(e) = crate::skills::upgrade_client(name)
                    {
                        eprintln!("Atlas {name} integration unchanged: {e}");
                    }
                }
            }
            service(true)?;
            println!(
                "Atlas {} installed at {}",
                env!("CARGO_PKG_VERSION"),
                exe().display()
            );
            if !dry {
                for _ in 0..80 {
                    if local("status", None).is_ok() {
                        println!("http://127.0.0.1:17843/");
                        if cmd == "install" && !args.iter().any(|x| x == "--quiet") {
                            let _ = dashboard();
                        }
                        return Ok(());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(300))
                }
                return Err("Service not responding. Check atlas.log".into());
            }
        }
        "uninstall" => {
            for name in ["codex", "claude", "cursor", "dsh"] {
                if Path::new(&format!(".agent-{name}")).exists() {
                    agent(name, false)?
                }
            }
            service(false)?;
            let link = home().join(".local/bin/atlas");
            if !dry && fs::read_link(&link).ok() == Some(exe()) {
                let _ = fs::remove_file(link);
            }
            #[cfg(unix)]
            if exe().exists() {
                fs::remove_file(exe()).map_err(|e| e.to_string())?
            }
            println!("Service and managed integrations removed. Local data retained.")
        }
        "assets" => assets()?,
        "init" | "remove" | "sync" => {
            let mut p = args
                .get(2)
                .map(|p| cwd.join(p))
                .unwrap_or_else(|| cwd.into());
            if cmd == "init" && args.get(2).is_none() {
                while !p.join(".git").exists() {
                    if !p.pop() {
                        return Err("Outside Git repository".into());
                    }
                }
            }
            let path = p.canonicalize().unwrap_or(p);
            println!(
                "{}",
                local(
                    "manage",
                    Some(json!({"op":if cmd=="init"{"add"}else{cmd},"root":path}))
                )?
            )
        }
        "doctor" | "status" => {
            if cmd == "doctor" {
                let mut checks = vec![
                    LIB,
                    "models/deepseek.json",
                    "models/e5.json",
                    "models/model.onnx",
                ];
                for m in crate::catalog::parts(&crate::model::selected())? {
                    if m.id != "e5" {
                        checks.extend([m.tokenizer, m.weights])
                    }
                }
                for p in checks {
                    let actual = digest(Path::new(p))?;
                    let expected = if p == LIB {
                        fs::read_to_string("models/runtime.sha256").unwrap_or_default()
                    } else {
                        include_str!("../assets.sha256")
                            .lines()
                            .find(|x| x.ends_with(p))
                            .unwrap()[..64]
                            .to_string()
                    };
                    if actual != expected {
                        return Err(format!("Invalid checksum {p}"));
                    }
                    println!("OK {p}")
                }
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&local("status", None)?).unwrap()
            )
        }
        "connect" | "disconnect" => agent(
            args.get(2).ok_or("Choose dsh, cursor, codex or claude")?,
            cmd == "connect",
        )?,
        "dashboard" => dashboard()?,
        "--version" | "version" => println!("{}", env!("CARGO_PKG_VERSION")),
        _ => println!(
            "Atlas {} • install [--no-dsh] | init [path] | sync [path] | remove [path] | status | team | doctor | dashboard | connect/disconnect dsh|codex|claude|cursor | update | uninstall | serve | mcp",
            env!("CARGO_PKG_VERSION")
        ),
    }
    Ok(())
}
fn dashboard() -> R {
    let url = "http://127.0.0.1:17843/";
    run(Command::new(if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(windows) {
        "explorer.exe"
    } else {
        "xdg-open"
    })
    .arg(url))
}
