use crate::{index::save, model::Model, performance, query::App};
use std::{
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    time::{Duration, Instant},
};

struct Job {
    root: String,
    path: String,
    digest: String,
    encoder: String,
    symbol: Option<usize>,
    text: String,
    code: String,
}
type Answer = (Job, Result<Vec<f32>, String>, u64);
pub struct Background {
    tx: SyncSender<Job>,
    rx: Receiver<Answer>,
    busy: bool,
}
impl Background {
    pub fn start() -> Self {
        let (tx, requests) = mpsc::sync_channel::<Job>(1);
        let (answers, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("atlas-index".into())
            .spawn(move || {
                let mut model: Option<Model> = None;
                loop {
                    let job = match requests.recv_timeout(Duration::from_secs(30)) {
                        Ok(j) => j,
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(_) => {
                            model = None;
                            continue;
                        }
                    };
                    let start = Instant::now();
                    let result = (|| {
                        if model.as_ref().is_none_or(|m| m.name != job.encoder) {
                            model = None;
                            model = Some(Model::load(&job.encoder).map_err(|e| e.to_string())?);
                        }
                        model
                            .as_mut()
                            .unwrap()
                            .encode(&job.text, &job.code)
                            .map_err(|e| e.to_string())
                    })();
                    if answers
                        .send((job, result, start.elapsed().as_micros() as u64))
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .expect("index worker");
        Self {
            tx,
            rx,
            busy: false,
        }
    }
    pub fn step(&mut self, app: &mut App) -> bool {
        if self.busy {
            let (j, v, us) = match self.rx.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => return true,
                Err(_) => return false,
            };
            self.busy = false;
            performance::indexed(us);
            if j.encoder == app.model.name
                && let Some(g) = app.graphs.get_mut(&j.root)
                && let Some(f) = g.files.get_mut(&j.path)
                && f.digest == j.digest
            {
                let v = match v {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("index worker: {e}");
                        return false;
                    }
                };
                let persist = if let Some(i) = j.symbol {
                    let Some(queue) = g.pending_functions.get_mut(&j.path) else {
                        return true;
                    };
                    if queue.last() != Some(&i) {
                        return true;
                    }
                    f.symbols[i].embedding = v;
                    queue.pop();
                    if queue.is_empty() {
                        g.pending_functions.remove(&j.path);
                        true
                    } else {
                        false
                    }
                } else {
                    g.pending_files.remove(&j.path);
                    f.vector = v;
                    f.encoder = j.encoder;
                    true
                };
                performance::invalidate();
                if persist && let Err(e) = save(&j.root, &j.path, f) {
                    eprintln!("save vectors: {e}")
                }
            }
        }
        if let Some(job) = next(app) {
            self.busy = self.tx.send(job).is_ok();
        }
        self.busy
    }
}
fn next(app: &App) -> Option<Job> {
    for functions in [false, true] {
        for (root, g) in &app.graphs {
            let (path, symbol) = if functions {
                let Some((path, queue)) = g.pending_functions.first_key_value() else {
                    continue;
                };
                (path, queue.last().copied())
            } else {
                let Some(path) = g.pending_files.first() else {
                    continue;
                };
                (path, None)
            };
            let f = &g.files[path];
            let (text, code) = if let Some(i) = symbol {
                let sym = &f.symbols[i];
                let mut calls: Vec<_> = sym.calls.iter().map(String::as_str).collect();
                calls.sort_unstable();
                let names = crate::search::words(&sym.name).join(" ");
                let info = format!(
                    "{} {} {path}",
                    calls.into_iter().take(12).collect::<Vec<_>>().join(" "),
                    sym.context
                );
                (
                    format!("passage: {names} {info}"),
                    format!("passage: {} {info}", sym.signature),
                )
            } else {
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
                (passage(false), passage(true))
            };
            return Some(Job {
                root: root.clone(),
                path: path.clone(),
                digest: f.digest.clone(),
                encoder: app.model.name.clone(),
                symbol,
                text,
                code,
            });
        }
    }
    None
}
