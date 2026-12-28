mod background;
mod catalog;
mod context;
mod control;
mod economy;
mod experiment;
mod performance;
mod routing;
mod search;
mod session;
mod setup;
mod skills;
mod split;
mod team;
#[cfg(unix)]
use std::os::unix::{fs::PermissionsExt, net::UnixListener};
mod auto;
mod index;
mod mcp;
mod model;
mod orchestration;
mod ptc;
mod query;
use index::Graph;
use notify::Watcher;
use query::App;
use serde_json::json;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    sync::mpsc,
    time::{Duration, Instant},
};
use tiny_http::{Header, Response, Server};
fn main() {
    let cwd = std::env::current_dir().unwrap();
    let dir = std::env::var_os("ATLAS_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| setup::home().join(".local/share/atlas"));
    fs::create_dir_all(&dir).unwrap();
    #[cfg(unix)]
    if std::env::var_os("ATLAS_HOME").is_none() {
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    std::env::set_current_dir(&dir).unwrap();
    let args: Vec<_> = std::env::args().collect();
    if args.get(1).is_some_and(|v| v == "prompt-hook") {
        if let Some(output) = routing::run(args.get(2).map(String::as_str).unwrap_or("")) {
            println!("{output}")
        }
        return;
    }
    if args
        .get(1)
        .is_some_and(|s| s != "serve" && s != "mcp" && s != "bundle")
    {
        if let Err(e) = setup::cli(&args, &cwd) {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    if args.get(1).map(String::as_str) == Some("mcp") {
        return mcp::proxy("atlas.sock");
    }
    if args.get(1).is_some_and(|s| s == "bundle") {
        if let Err(e) = setup::assets() {
            eprintln!("{e}");
            std::process::exit(1)
        }
        fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open("projects.txt")
            .unwrap();
    }
    let host = format!(
        "127.0.0.1:{}",
        std::env::var("ATLAS_PORT").unwrap_or("17843".into())
    );
    let server = Server::http(&host).unwrap();
    let _ = fs::remove_file("atlas.sock");
    #[cfg(unix)]
    let listener = UnixListener::bind("atlas.sock").unwrap();
    #[cfg(unix)]
    fs::set_permissions("atlas.sock", fs::Permissions::from_mode(0o600)).unwrap();
    #[cfg(windows)]
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    #[cfg(windows)]
    let secret = {
        let mut buf = [0u8; 32];
        getrandom::fill(&mut buf).unwrap();
        let key = blake3::hash(&buf).to_hex().to_string();
        fs::write(
            "atlas.sock",
            format!("{:05}{}", listener.local_addr().unwrap().port(), key),
        )
        .unwrap();
        key
    };
    #[cfg(unix)]
    type Stream = std::os::unix::net::UnixStream;
    #[cfg(windows)]
    type Stream = std::net::TcpStream;
    enum Event {
        Local(Stream, serde_json::Value),
        Http(tiny_http::Request),
    }
    // Both transports wake the graph owner immediately. Bound queued work and
    // keep slow input off the graph thread.
    let (send, events) = mpsc::sync_channel(32);
    let web = send.clone();
    std::thread::spawn(move || {
        for req in server.incoming_requests() {
            if web.send(Event::Http(req)).is_err() {
                break;
            }
        }
    });
    for _ in 0..2 {
        let listener = listener.try_clone().unwrap();
        let send = send.clone();
        #[cfg(windows)]
        let secret = secret.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { break };
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let mut reader = BufReader::new((&stream).take(4_000_000));
                #[cfg(windows)]
                {
                    let mut key = String::new();
                    if reader.read_line(&mut key).is_err() || key.trim() != secret {
                        continue;
                    }
                }
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok()
                    && let Ok(m) = serde_json::from_str(&line)
                    && send.send(Event::Local(stream, m)).is_err()
                {
                    break;
                }
            }
        });
    }
    let mut sys = sysinfo::System::new();
    let mut hints = routing::Hints::default();
    let mut app = App {
        team: Default::default(),
        experiment: Default::default(),
        sessions: Default::default(),
        metrics_dirty: false,
        metrics: control::read("metrics.json"),
        graphs: Default::default(),
        model: model::Model::open().unwrap(),
        tok: tokenizers::Tokenizer::from_file("models/deepseek.json").unwrap(),
    };
    performance::configure(control::settings()["cache_mib"].as_u64().unwrap_or(32));
    let mut background = background::Background::start();
    let (tx, rx) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(move |e: notify::Result<notify::Event>| {
        if let Ok(e) = e {
            let _ = tx.send(e.paths);
        }
    })
    .unwrap();
    // macOS may block directory opens while waiting for the user's permission.
    let mut pending_access = Vec::new();
    for root in control::roots() {
        let path = root.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(fs::read_dir(path).map(drop));
        });
        match rx.recv_timeout(Duration::from_millis(250)) {
            Ok(Ok(())) => (),
            Ok(Err(e)) => {
                eprintln!("Cannot open {root}: {e}");
                continue;
            }
            Err(_) => {
                pending_access.push((root, rx));
                continue;
            }
        }
        let root = root.as_str();
        if let Err(e) = watcher.watch(Path::new(root), notify::RecursiveMode::Recursive) {
            eprintln!("watch {e}")
        }
        let mut g = Graph::default();
        g.sync(root);
        eprintln!("{root}: {} files, {} restored", g.files.len(), g.restored);
        app.graphs.insert(root.to_string(), g);
    }
    let mut paths_by_root =
        std::collections::HashMap::<String, std::collections::HashSet<String>>::new();
    let (download_tx, download_rx) = mpsc::channel::<(tiny_http::Request, Result<(), String>)>();
    let mut downloading = false;
    let mut dirty = std::collections::HashMap::new();
    let mut embed = true;
    let mut last = Instant::now();
    let mut metrics_flush = Instant::now();
    loop {
        pending_access.retain(|(root, rx)| {
            match rx.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(_) => return false,
                Ok(Err(e)) => {
                    eprintln!("Cannot open {root}: {e}");
                    return false;
                }
                Ok(Ok(())) => (),
            }
            if !app.graphs.contains_key(root) && control::roots().contains(root) {
                if let Err(e) = watcher.watch(Path::new(root), notify::RecursiveMode::Recursive) {
                    eprintln!("watch {e}")
                }
                let mut g = Graph::default();
                g.sync(root);
                app.graphs.insert(root.clone(), g);
                embed = true;
            }
            false
        });
        if let Ok((req, result)) = download_rx.try_recv() {
            downloading = false;
            let _ = req.respond(Response::from_string(
                result
                    .map(|_| json!({"ok":true}))
                    .unwrap_or_else(|e| json!({"error":e}))
                    .to_string(),
            ));
        }
        for paths in rx.try_iter() {
            for path in paths {
                for root in app.graphs.keys() {
                    if let Ok(rel) = path.strip_prefix(root)
                        && !rel.components().any(|c| {
                            matches!(
                                c.as_os_str().to_str(),
                                Some(
                                    ".git"
                                        | ".codegraph"
                                        | "target"
                                        | "node_modules"
                                        | "dist"
                                        | "third_party"
                                )
                            )
                        })
                    {
                        paths_by_root
                            .entry(root.clone())
                            .or_default()
                            .insert(rel.to_string_lossy().to_string());
                        dirty.insert(root.clone(), Instant::now());
                    }
                }
            }
        }
        if last.elapsed() > Duration::from_secs(300) {
            for root in app.graphs.keys() {
                paths_by_root.remove(root);
                dirty.entry(root.clone()).or_insert(Instant::now());
            }
            last = Instant::now()
        }
        dirty.retain(|root, t| {
            if t.elapsed() < Duration::from_millis(450) {
                return true;
            }
            let paths = paths_by_root.remove(root);
            let Some(g) = app.graphs.get_mut(root) else {
                return false;
            };
            let changed = g.scan(root, paths.as_ref());
            if !changed.is_empty() {
                embed = true;
                eprintln!("Updated {} files", changed.len())
            }
            false
        });
        app.sessions.expire();
        app.experiment.splits.expire();
        // Switched off in the panel: keep the index on disk but do no local inference.
        embed &= control::enabled();
        let event = events.recv_timeout(Duration::from_millis(if embed { 1 } else { 50 }));
        if let Ok(Event::Local(mut stream, m)) = event {
            if m["method"] == "atlas/route" {
                if let Some(note) = hints.route(&mut app, &m["params"]) {
                    let _ = stream.write_all(note.as_bytes());
                }
            } else if m["method"] == "atlas/brief" {
                if let Some(brief) = team::brief(&app, &m["params"]) {
                    let _ = write!(stream, "{brief}");
                }
            } else if m["method"] == "atlas/team" {
                if team::event(&mut app, &m["params"]).is_some() {
                    let _ = stream.write_all(b"ok");
                }
            } else if m["method"] == "atlas/guard" {
                let (result, refresh) = split::guard(&mut app, &m["params"]);
                let _ = stream.write_all(result.as_bytes());
                if let Some((root, file)) = refresh {
                    paths_by_root.entry(root.clone()).or_default().insert(file);
                    dirty.insert(root, Instant::now() - Duration::from_millis(450));
                }
            } else if m["method"] == "atlas/split" {
                if let Some(reply) = split::lookup(&mut app, &m["params"]) {
                    let _ = write!(stream, "{reply}");
                }
            } else if m["method"] == "atlas/reuse" || m["method"] == "atlas/history" {
                let settings = control::settings();
                if control::enabled()
                    && experiment::enabled(&settings)
                    && let Some(root) = m["params"]["cwd"].as_str().and_then(context::project)
                    && app.graphs.contains_key(&root)
                {
                    if m["method"] == "atlas/history" {
                        let flags = json!({"reuse":settings["reuse_reads"]==true,"history":settings["compact_history"]==true});
                        let _ = write!(stream, "{flags}");
                    } else if settings["reuse_reads"] == true {
                        let _ = stream.write_all(b"ok");
                    }
                }
            } else if m["method"] == "atlas/usage" {
                let _ = context::usage(&mut app, &m["params"]);
            } else if m["method"] == "atlas/context" {
                if let Some(note) = context::lookup(&mut app, &m["params"]) {
                    let _ = stream.write_all(note.as_bytes());
                }
            } else {
                let _ = write!(stream, "{}", mcp::call(&mut app, m));
            }
            drop(stream);
        } else if let Ok(Event::Http(mut req)) = event {
            let manage = req.method() == &tiny_http::Method::Post
                && req.url() == "/manage"
                && req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("X-Atlas") && h.value.as_str() == "manage")
                && req.headers().iter().any(|h| {
                    h.field.equiv("Origin") && h.value.as_str() == format!("http://{host}")
                });
            if !manage && req.method() != &tiny_http::Method::Get
                || !req
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("Host") && h.value.as_str() == host)
                || req.headers().iter().any(|h| {
                    h.field.equiv("Origin") && h.value.as_str() != format!("http://{host}")
                })
            {
                let _ = req.respond(Response::empty(403));
                continue;
            }
            let (mime, body) = if manage {
                let parsed =
                    serde_json::from_reader::<_, serde_json::Value>(req.as_reader().take(100000))
                        .map_err(|e| e.to_string());
                if let Ok(a) = &parsed
                    && a["op"] == "download"
                    && a["model"]
                        .as_str()
                        .is_some_and(|m| catalog::parts(m).is_ok())
                    && !downloading
                {
                    let model = a["model"].as_str().unwrap().to_string();
                    let tx = download_tx.clone();
                    downloading = true;
                    std::thread::spawn(move || {
                        let _ = tx.send((req, setup::models(&model)));
                    });
                    continue;
                }
                performance::invalidate();
                let result = parsed.and_then(|a| control::manage(&mut app, &mut watcher, a));
                embed = true;
                (
                    "application/json",
                    result.unwrap_or_else(|e| json!({"error":e})).to_string(),
                )
            } else if let Some(id) = req.url().strip_prefix("/progress/") {
                (
                    "application/json",
                    catalog::progress(id)
                        .unwrap_or_else(|e| json!({"error":e}))
                        .to_string(),
                )
            } else if req.url() == "/health" {
                (
                    "application/json",
                    json!({"service":"atlas","version":env!("CARGO_PKG_VERSION")}).to_string(),
                )
            } else if let Some(q) = req.url().strip_prefix("/team?") {
                let root = form_urlencoded::parse(q.as_bytes())
                    .find(|(k, _)| k == "root")
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default();
                ("application/json", team::snapshot(&app, &root).to_string())
            } else if req.url() == "/status" {
                (
                    "application/json",
                    control::status(&app, &mut sys).to_string(),
                )
            } else if req.url() == "/" {
                ("text/html", include_str!("../index.html").to_string())
            } else {
                let mut p = json!({});
                for (k, v) in form_urlencoded::parse(
                    req.url().split_once('?').unwrap_or_default().1.as_bytes(),
                ) {
                    p[k.as_ref()] = match k.as_ref() {
                        "id" | "depth" => json!(v.parse::<u64>().ok()),
                        "semantic" => json!(v == "1"),
                        _ => json!(v),
                    }
                }
                let d = app
                    .query(&p, "dashboard")
                    .unwrap_or_else(|e| json!({"error":e}));
                ("application/json", d.to_string())
            };
            let _ = req.respond(
                Response::from_string(body)
                    .with_header(
                        Header::from_bytes("Content-Type", format!("{mime}; charset=utf-8"))
                            .unwrap(),
                    )
                    .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
                    .with_header(Header::from_bytes("X-Frame-Options", "DENY").unwrap()),
            );
        }
        // Coalesce bursts of MCP calls into a single atomic statistics write.
        if app.metrics_dirty && metrics_flush.elapsed() >= Duration::from_millis(250) {
            app.metrics_dirty = control::write("./metrics.json", &app.metrics).is_err();
            metrics_flush = Instant::now();
        }
        embed |= std::mem::take(&mut app.experiment.wake);
        if embed {
            embed = background.step(&mut app)
        }
    }
}
