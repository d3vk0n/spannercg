use crate::index::{Graph, Id};
use std::collections::{HashMap, HashSet};

pub(crate) fn words(text: &str) -> Vec<String> {
    let mut out = vec![];
    for word in text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
    {
        let mut start = 0;
        let mut prev = None;
        let mut chars = word.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            if c.is_uppercase()
                && prev.is_some_and(|p: char| {
                    p.is_lowercase()
                        || p.is_numeric()
                        || chars.peek().is_some_and(|(_, n)| n.is_lowercase())
                })
            {
                out.push(word[start..i].to_lowercase());
                start = i;
            }
            prev = Some(c);
        }
        out.push(word[start..].to_lowercase());
    }
    out
}

#[derive(Default)]
pub(crate) struct Lexicon {
    postings: HashMap<String, HashMap<Id, usize>>,
    docs: HashMap<Id, Vec<String>>,
    total: usize,
}
impl Lexicon {
    pub(crate) fn insert(&mut self, id: Id, text: &str) {
        let terms = words(text);
        self.total += terms.len();
        for t in &terms {
            *self
                .postings
                .entry(t.clone())
                .or_default()
                .entry(id)
                .or_default() += 1;
        }
        self.docs.insert(id, terms);
    }
    pub(crate) fn remove(&mut self, id: Id) {
        if let Some(terms) = self.docs.remove(&id) {
            self.total -= terms.len();
            for t in terms {
                if let Some(p) = self.postings.get_mut(&t) {
                    p.remove(&id);
                    if p.is_empty() {
                        self.postings.remove(&t);
                    }
                }
            }
        }
    }
    fn bm25(&self, q: &str) -> HashMap<Id, f32> {
        let n = self.docs.len() as f32;
        let avg = self.total.max(1) as f32 / n.max(1.);
        let mut scores = HashMap::new();
        for term in words(q).into_iter().take(32).collect::<HashSet<_>>() {
            if let Some(p) = self.postings.get(&term) {
                let idf = ((n + 1.) / (p.len() as f32 + 0.5)).ln();
                for (&id, &tf) in p {
                    let len = self.docs[&id].len() as f32;
                    let tf = tf as f32;
                    *scores.entry(id).or_default() +=
                        idf * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * len / avg));
                }
            }
        }
        scores
    }
}

impl Graph {
    pub(crate) fn relevance(&self, q: &str) -> (HashMap<Id, f32>, HashSet<Id>) {
        let mut scores = self.lexicon.bm25(q);
        let direct = scores.keys().copied().collect();
        // Propagate only from a small set of lexical seeds, discount ambiguous edges.
        let mut seeds: Vec<_> = scores.iter().map(|(&id, &v)| (id, v)).collect();
        seeds.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        for (id, v) in seeds.into_iter().take(8) {
            for (other, _, kind) in self.adjacent(id, "") {
                let weight = match kind {
                    "calls" => 0.18,
                    "possible_call" => 0.03,
                    _ => continue,
                };
                *scores.entry(other).or_default() += weight * v;
            }
        }
        (scores, direct)
    }
}

#[test]
fn lexical_updates() {
    assert_eq!(
        words("getHTTPResponse validate_accessToken"),
        ["get", "http", "response", "validate", "access", "token"]
    );
    let mut l = Lexicon::default();
    l.insert(1, "getUserPermissions");
    l.insert(2, "getUser");
    let s = l.bm25("user permissions");
    assert!(s[&1] > s[&2]);
    l.remove(1);
    assert!(l.bm25("permissions").is_empty());
}
