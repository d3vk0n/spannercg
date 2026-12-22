use serde_json::{Value, json};
use std::path::Path;
pub struct Encoder {
    pub id: &'static str,
    pub label: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    pub weights: &'static str,
    pub tokenizer: &'static str,
    pub dimensions: usize,
    pub mib: usize,
    pub usage: &'static str,
}
pub const MODELS: [Encoder; 4] = [
    Encoder {
        id: "e5",
        label: "Multilingual E5 Small",
        repo: "Xenova/multilingual-e5-small",
        revision: "main",
        weights: "models/model.onnx",
        tokenizer: "models/e5.json",
        dimensions: 384,
        mib: 129,
        usage: "Для повседневных запросов на русском и других языках. Выбрана по умолчанию.",
    },
    Encoder {
        id: "e5-base",
        label: "Multilingual E5 Base",
        repo: "Xenova/multilingual-e5-base",
        revision: "1ec9243030a27d1a115d5c340572074c125b58b2",
        weights: "models/e5-base.onnx",
        tokenizer: "models/e5-base.json",
        dimensions: 768,
        mib: 282,
        usage: "Для поиска по описанию задачи на русском и других языках. Требует больше памяти, чем E5 Small.",
    },
    Encoder {
        id: "jina-code",
        label: "Jina Embeddings v2 Base Code",
        repo: "jinaai/jina-embeddings-v2-base-code",
        revision: "516f4baf13dec4ddddda8631e019b5737c8bc250",
        weights: "models/jina-code.onnx",
        tokenizer: "models/jina-code.json",
        dimensions: 768,
        mib: 157,
        usage: "Для поиска по коду и сигнатурам. Запрос лучше сформулировать на английском.",
    },
    Encoder {
        id: "mini",
        label: "MiniLM L6 v2",
        repo: "Xenova/all-MiniLM-L6-v2",
        revision: "main",
        weights: "models/mini.onnx",
        tokenizer: "models/mini.json",
        dimensions: 384,
        mib: 23,
        usage: "Самая компактная модель. Для коротких запросов на английском.",
    },
];
pub fn get(id: &str) -> Result<&'static Encoder, String> {
    MODELS
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Unknown model: {id}"))
}
pub const HYBRID: &str = "hybrid";
pub fn parts(id: &str) -> Result<Vec<&'static Encoder>, String> {
    if id == HYBRID {
        Ok(vec![get("e5-base")?, get("jina-code")?])
    } else {
        Ok(vec![get(id)?])
    }
}
pub fn list() -> Vec<Value> {
    let mut entries:Vec<Value>=
    MODELS.iter().map(|m|json!({"id":m.id,"label":m.label,"repo":m.repo,"mib":m.mib,"dimensions":m.dimensions,"usage":m.usage,"local":Path::new(m.weights).is_file()&&Path::new(m.tokenizer).is_file()})).collect();
    let local = parts(HYBRID)
        .unwrap()
        .iter()
        .all(|m| Path::new(m.weights).is_file() && Path::new(m.tokenizer).is_file());
    entries.insert(0,json!({"id":HYBRID,"label":"E5 Base + Jina Code","dimensions":"2 × 768","mib":439,"local":local,"usage":"Две модели ищут по именам и сигнатурам. Результаты объединяются по рангам."}));
    entries
}

pub fn progress(id: &str) -> Result<Value, String> {
    let bytes = parts(id)?
        .into_iter()
        .flat_map(|m| [m.weights, m.tokenizer])
        .map(|file| {
            let tmp = Path::new(&format!("{file}.part-{}", std::process::id())).to_path_buf();
            std::fs::metadata(tmp)
                .or_else(|_| std::fs::metadata(file))
                .map_or(0, |m| m.len())
        })
        .sum::<u64>();
    Ok(json!({"bytes":bytes}))
}

#[test]
fn catalog_assets_are_pinned() {
    let checks = include_str!("../assets.sha256");
    for m in &MODELS {
        assert_eq!(MODELS.iter().filter(|x| x.id == m.id).count(), 1);
        for p in [m.weights, m.tokenizer] {
            assert_eq!(
                checks
                    .lines()
                    .filter(|l| l.ends_with(&format!("  {p}")))
                    .count(),
                1
            )
        }
    }
    assert!(get("../unregistered").is_err())
}
