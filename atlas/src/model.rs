use ort::{session::Session, value::Tensor};
use tokenizers::Tokenizer;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub fn selected() -> String {
    crate::control::settings()["model"]
        .as_str()
        .unwrap_or("e5")
        .into()
}
pub struct Model {
    pub name: String,
    primary: Runner,
    secondary: Option<Worker>,
}
// One persistent worker for Jina; the graph thread runs E5. A bounded
// channel prevents runaway queuing, and preserves the two-vector order.
struct Worker {
    input: std::sync::mpsc::SyncSender<String>,
    output: std::sync::mpsc::Receiver<Result<Vec<f32>>>,
}
impl Worker {
    fn start(mut model: Runner) -> Result<Self> {
        let (input, requests) = std::sync::mpsc::sync_channel::<String>(1);
        let (responses, output) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("atlas-jina".into())
            .spawn(move || {
                for text in requests {
                    if responses.send(model.embed(&text)).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { input, output })
    }
}
struct Runner {
    name: String,
    session: Session,
    tok: Tokenizer,
}
impl Model {
    pub fn open() -> Result<Self> {
        let lib = std::env::current_dir()?.join(crate::setup::LIB);
        ort::init_from(lib.to_string_lossy()).commit()?;
        Self::load(&selected())
    }
    pub fn load(name: &str) -> Result<Self> {
        let parts = crate::catalog::parts(name)?;
        Ok(Self {
            name: name.into(),
            primary: Runner::load(parts[0].id)?,
            secondary: parts
                .get(1)
                .map(|p| Runner::load(p.id).and_then(Worker::start))
                .transpose()?,
        })
    }
    pub fn encode(&mut self, text: &str, code: &str) -> Result<Vec<f32>> {
        let Some(second) = &self.secondary else {
            return self.primary.embed(if self.primary.name == "jina-code" {
                code
            } else {
                text
            });
        };
        second
            .input
            .send(code.to_owned())
            .map_err(|_| "Jina worker unavailable")?;
        let first = self.primary.embed(text);
        // Always drain the corresponding response, even if E5 failed.
        let other = second.output.recv()?;
        let mut v = first?;
        v.extend(other?);
        Ok(v)
    }
}
impl Runner {
    fn load(name: &str) -> Result<Self> {
        let m = crate::catalog::get(name)?;
        let session = Session::builder()?
            .with_intra_threads(2)?
            .commit_from_file(m.weights)?;
        let mut tok = Tokenizer::from_file(m.tokenizer)?;
        tok.with_padding(None);
        let mut model = Self {
            session,
            tok,
            name: name.into(),
        };
        let probe = model.embed("query: source code")?;
        if probe.len() != m.dimensions
            || probe.iter().any(|v| !v.is_finite())
            || probe.iter().all(|v| *v == 0.)
        {
            return Err("Invalid embedding output".into());
        }
        Ok(model)
    }
    pub fn embed(&mut self, s: &str) -> Result<Vec<f32>> {
        let s = if !self.name.starts_with("e5") {
            s.strip_prefix("query: ")
                .or_else(|| s.strip_prefix("passage: "))
                .unwrap_or(s)
        } else {
            s
        };
        let enc = self.tok.encode(s, true)?;
        let mut ids: Vec<i64> = enc.get_ids().iter().map(|&x| x as i64).collect();
        let limit = if self.name == "jina-code" { 256 } else { 128 };
        if ids.len() > limit {
            let last = *ids.last().unwrap();
            ids.truncate(limit);
            ids[limit - 1] = last;
        }
        let n = ids.len();
        let input = Tensor::from_array(([1, n], ids))?;
        let mask = Tensor::from_array(([1, n], vec![1i64; n]))?;
        let output = if self
            .session
            .inputs
            .iter()
            .any(|i| i.name == "token_type_ids")
        {
            self.session.run(ort::inputs!["input_ids"=>input,"attention_mask"=>mask,"token_type_ids"=>Tensor::from_array(([1,n],vec![0i64;n]))?])?
        } else {
            self.session
                .run(ort::inputs!["input_ids"=>input,"attention_mask"=>mask])?
        };
        let (shape, data) = output[0].try_extract_tensor::<f32>()?;
        let mut v = vec![0.0; *shape.last().unwrap() as usize];
        for row in data.chunks(v.len()) {
            for (a, b) in v.iter_mut().zip(row) {
                *a += b
            }
        }
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-8);
        for x in &mut v {
            *x /= norm
        }
        Ok(v)
    }
}
pub fn count(tok: &Tokenizer, s: &str) -> usize {
    crate::performance::tokens(s, || tok.encode(s, false).unwrap().len())
}
pub fn fit(tok: &Tokenizer, s: &str, budget: usize) -> String {
    if s.is_empty() {
        return String::new();
    }
    let enc = tok.encode(s, false).unwrap();
    if enc.len() <= budget {
        return s.into();
    }
    let mut n = budget.saturating_sub(12);
    loop {
        let out = format!(
            "{}\n… [truncated]",
            tok.decode(&enc.get_ids()[..n], false).unwrap_or_default()
        );
        if count(tok, &out) <= budget || n == 0 {
            return out;
        }
        n = n.saturating_sub(4)
    }
}

// Preserve JSON and keep the selected symbol even on a small budget.
pub fn bounded(tok: &Tokenizer, mut v: serde_json::Value, budget: usize) -> String {
    use serde_json::json;
    let original = v.to_string();
    if count(tok, &original) <= budget {
        return original;
    }
    if let Some(items) = v.as_array_mut() {
        // Preserve the highest-risk change even when a single file exceeds the budget.
        if items
            .first()
            .is_some_and(|x| x.get("potential_dependents").is_some())
        {
            for limit in [8, 3, 1] {
                for file in items.iter_mut() {
                    for field in [
                        "symbols",
                        "potential_dependents",
                        "routes_added",
                        "routes_removed",
                    ] {
                        if let Some(list) = file.get_mut(field).and_then(|v| v.as_array_mut()) {
                            list.truncate(limit);
                        }
                    }
                }
                let mut size = items.len();
                while size > 0 {
                    let text = json!({"items":&items[..size],"truncated":true}).to_string();
                    if count(tok, &text) <= budget {
                        return text;
                    }
                    size /= 2;
                }
            }
            let first = &items[0];
            let top = &first["symbols"][0];
            let compact=json!({"file":first["file"],"name":top["name"],"line":top["line"],"change":top["change"],"truncated":true}).to_string();
            if count(tok, &compact) <= budget {
                return compact;
            }
        }
        // A grouped compact search can have all 30 matches in one file.
        if items.first().is_some_and(|row| row["hits"].is_array()) {
            loop {
                let mut shrunk = false;
                for row in items.iter_mut() {
                    if let Some(hits) = row["hits"].as_array_mut()
                        && hits.len() > 1
                    {
                        hits.truncate(hits.len().div_ceil(2));
                        shrunk = true;
                    }
                }
                if !shrunk {
                    break;
                }
                let text = json!({"items":items,"truncated":true}).to_string();
                if count(tok, &text) <= budget {
                    return text;
                }
            }
        }
        let mut size = items.len();
        while size > 0 {
            size = size * 3 / 4;
            items.truncate(size);
            let text = json!({"items":items,"truncated":true}).to_string();
            if count(tok, &text) <= budget {
                return text;
            }
        }
    }
    if v.is_object() {
        v["truncated"] = json!(true);
        let source = v.as_object_mut().unwrap().remove("source");
        for key in [
            "hits",
            "alternatives",
            "api_links",
            "dependencies",
            "callers",
            "tests",
            "links",
            "rows",
            "projects",
        ] {
            while v[key].as_array().is_some_and(|x| !x.is_empty())
                && count(tok, &v.to_string()) > budget * 2 / 3
            {
                let items = v[key].as_array_mut().unwrap();
                items.truncate(items.len() * 2 / 3);
            }
        }
        for key in ["architecture", "memory"] {
            if let Some(s) = v[key].as_str() {
                v[key] = json!(fit(tok, s, (budget / 6).max(16)))
            }
        }
        if let Some(s) = source.as_ref().and_then(|v| v.as_str()) {
            let left = budget.saturating_sub(count(tok, &v.to_string()) + 10);
            if left > 20 {
                v["source"] = json!(fit(tok, s, left));
            }
        }
        if count(tok, &v.to_string()) <= budget {
            return v.to_string();
        }
        for key in ["primary", "symbol"] {
            if let Some(n) = v.get(key) {
                let out=json!({"id":n["id"],"name":n["name"],"file":n["file"],"line":n["line"],"truncated":true}).to_string();
                if count(tok, &out) <= budget {
                    return out;
                }
            }
        }
    }
    json!({"truncated":true,"hint":"Increase token_budget"}).to_string()
}
