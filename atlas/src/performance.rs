// Service state lives on the graph thread. Never cache prompts or source bodies.
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap, VecDeque},
    time::Instant,
};
type Key = [u8; 32];
type Rank = Vec<(i32, usize, u64)>;
#[derive(Default)]
struct Lru<T> {
    entries: HashMap<Key, (T, u64, usize)>,
    order: BTreeMap<u64, Key>,
    clock: u64,
    bytes: usize,
    limit: usize,
    hits: u64,
    misses: u64,
}
impl<T: Clone> Lru<T> {
    fn get(&mut self, key: &Key) -> Option<T> {
        if self.limit == 0 {
            return None;
        }
        let Some((v, t, _)) = self.entries.get_mut(key) else {
            self.misses += 1;
            return None;
        };
        self.hits += 1;
        self.clock += 1;
        self.order.remove(t);
        *t = self.clock;
        self.order.insert(*t, *key);
        Some(v.clone())
    }
    fn put(&mut self, key: Key, v: T, size: usize) {
        let size = size + 256;
        if size > self.limit {
            return;
        }
        if let Some((_, t, n)) = self.entries.remove(&key) {
            self.order.remove(&t);
            self.bytes -= n;
        }
        while self.bytes + size > self.limit {
            let (_, old) = self.order.pop_first().unwrap();
            self.bytes -= self.entries.remove(&old).unwrap().2;
        }
        self.clock += 1;
        self.bytes += size;
        self.order.insert(self.clock, key);
        self.entries.insert(key, (v, self.clock, size));
    }
    fn clear(&mut self) {
        self.entries = HashMap::new();
        self.order.clear();
        self.bytes = 0;
    }
    fn stats(&self) -> Value {
        json!({"hits":self.hits,"misses":self.misses,"bytes":self.bytes,"entries":self.entries.len()})
    }
}
#[derive(Default)]
struct Perf {
    generation: u64,
    tokens: Lru<usize>,
    vectors: Lru<Vec<f32>>,
    ranks: Lru<Rank>,
    maps: Lru<Option<(Instant, String)>>,
    samples: HashMap<String, VecDeque<u64>>,
    model_us: u64,
    model_calls: u64,
    index_us: u64,
    index_calls: u64,
}
thread_local! {static PERF:RefCell<Perf>=RefCell::default();}
pub fn configure(mib: u64) {
    let bytes = mib.min(512) as usize * 1048576;
    PERF.with_borrow_mut(|p| {
        p.tokens.limit = bytes / 4;
        p.maps.limit = (bytes / 32).min(2 * 1048576);
        p.ranks.limit = bytes / 4 - p.maps.limit;
        p.maps.clear();
        p.vectors.limit = bytes / 2;
        p.tokens.clear();
        p.ranks.clear();
        p.vectors.clear();
    });
}
pub fn reset() {
    let mib = PERF.with_borrow(|p| p.vectors.limit / 524288);
    PERF.with_borrow_mut(|p| *p = Perf::default());
    configure(mib as u64);
}
pub(crate) fn generation() -> u64 {
    PERF.with_borrow(|p| p.generation)
}
pub fn invalidate() {
    PERF.with_borrow_mut(|p| {
        p.generation = p.generation.wrapping_add(1);
        p.ranks.clear();
        p.maps.clear();
    })
}
// Same invalidation boundary as semantic ranks, including background embeddings.
// The only cached payload is a bounded list of symbol references.
pub(crate) fn context_map(
    root: &str,
    session: &str,
    query: &str,
    build: impl FnOnce() -> Result<Option<String>, String>,
) -> Result<Option<String>, String> {
    let key = *blake3::hash(format!("{root}\0{session}\0{query}").as_bytes()).as_bytes();
    if let Some(text) = PERF.with_borrow_mut(|p| {
        let maps = &mut p.maps;
        if let Some((Some((created, _)), stamp, _)) = maps.entries.get(&key)
            && created.elapsed().as_secs() >= 1800
        {
            maps.order.remove(stamp);
            maps.bytes -= maps.entries.remove(&key).unwrap().2;
        }
        maps.get(&key).flatten().map(|(_, text)| text)
    }) {
        return Ok(Some(text));
    }
    let text = build()?;
    if let Some(value) = &text {
        PERF.with_borrow_mut(|p| {
            p.maps
                .put(key, Some((Instant::now(), value.clone())), value.len())
        });
    }
    Ok(text)
}

pub fn tokens(text: &str, compute: impl FnOnce() -> usize) -> usize {
    let key = *blake3::hash(text.as_bytes()).as_bytes();
    if let Some(n) = PERF.with_borrow_mut(|p| p.tokens.get(&key)) {
        return n;
    }
    let n = compute();
    PERF.with_borrow_mut(|p| p.tokens.put(key, n, 8));
    n
}
pub fn vector(model: &mut crate::model::Model, q: &str) -> Result<Vec<f32>, String> {
    let key = *blake3::hash(format!("{}\0{q}", model.name).as_bytes()).as_bytes();
    if let Some(v) = PERF.with_borrow_mut(|p| p.vectors.get(&key)) {
        return Ok(v);
    }
    let start = Instant::now();
    let v = model.encode(q, q).map_err(|e| e.to_string())?;
    PERF.with_borrow_mut(|p| {
        p.model_us += start.elapsed().as_micros() as u64;
        p.model_calls += 1;
        p.vectors.put(key, v.clone(), v.len() * 4);
    });
    Ok(v)
}
pub fn rank(
    root: &str,
    q: &str,
    semantic: bool,
    compute: impl FnOnce() -> Result<Rank, String>,
) -> Result<Rank, String> {
    let key = *blake3::hash(format!("{root}\0{semantic}\0{q}").as_bytes()).as_bytes();
    if let Some(v) = PERF.with_borrow_mut(|p| p.ranks.get(&key)) {
        return Ok(v);
    }
    let v = compute()?;
    PERF.with_borrow_mut(|p| {
        p.ranks.put(
            key,
            v.clone(),
            v.len() * std::mem::size_of::<(i32, usize, u64)>(),
        )
    });
    Ok(v)
}
pub fn sample(name: &str, us: u64) {
    PERF.with_borrow_mut(|p| {
        let samples = p.samples.entry(name.into()).or_default();
        if samples.len() >= 256 {
            samples.pop_front();
        }
        samples.push_back(us);
    });
}
pub fn indexed(us: u64) {
    PERF.with_borrow_mut(|p| {
        p.index_us += us;
        p.index_calls += 1;
    })
}
pub fn status() -> Value {
    PERF.with_borrow(|p| {
        let mut latency = json!({});
        for (name, times) in &p.samples {
            let mut v = times.iter().copied().collect::<Vec<_>>();
            v.sort_unstable();
            let p95 = v[(95 * v.len()).div_ceil(100) - 1];
            latency[name] = json!(p95 as f64 / 1000.);
        }
        json!({
            "cache": {
                "tokens": p.tokens.stats(),
                "vectors": p.vectors.stats(),
                "ranking": p.ranks.stats(),
                "maps": p.maps.stats()
            },
            "model_ms": p.model_us / 1000,
            "model_calls": p.model_calls,
            "index_ms": p.index_us / 1000,
            "index_calls": p.index_calls,
            "p95": latency
        })
    })
}
#[test]
fn eviction() {
    let mut c = Lru {
        limit: 520,
        ..Default::default()
    };
    c.put([1; 32], 1, 4);
    c.put([2; 32], 2, 4);
    assert_eq!(c.get(&[1; 32]), Some(1));
    c.put([3; 32], 3, 4);
    assert_eq!(c.get(&[2; 32]), None);
    assert_eq!(c.bytes, 520);
    configure(1);
    rank("a", "q", true, || Ok(vec![])).unwrap();
    rank("a", "q", true, || panic!()).unwrap();
    invalidate();
    assert!(rank("a", "q", true, || Err("new".into())).is_err());
}

#[test]
fn scoped_maps_expire_and_follow_index_invalidation() {
    configure(1);
    let load = || Ok(Some("references".to_owned()));
    let first = context_map("/a", "s", "task", load).unwrap();
    assert_eq!(context_map("/a", "s", "task", || panic!()).unwrap(), first);
    for (root, tag, q) in [
        ("/b", "s", "task"),
        ("/a", "t", "task"),
        ("/a", "s", "task2"),
    ] {
        assert_eq!(context_map(root, tag, q, || Ok(None)).unwrap(), None);
    }
    PERF.with_borrow_mut(|p| {
        for (v, _, _) in p.maps.entries.values_mut() {
            v.as_mut().unwrap().0 -= std::time::Duration::from_secs(1801);
        }
    });
    assert_eq!(context_map("/a", "s", "task", || Ok(None)).unwrap(), None);
    context_map("/a", "s", "task", load).unwrap();
    invalidate();
    assert_eq!(context_map("/a", "s", "task", || Ok(None)).unwrap(), None);
    configure(0);
    context_map("/a", "s", "task", load).unwrap();
    assert_eq!(context_map("/a", "s", "task", || Ok(None)).unwrap(), None);
}
