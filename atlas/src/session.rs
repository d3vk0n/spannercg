// Only fingerprints of delivered lines are kept. Clients must acknowledge a
// visible base explicitly because one MCP transport can serve several chats.
use crate::model::{bounded, count};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};
use tokenizers::Tokenizer;

type Digest = [u8; 32];
struct Entry {
    scope: Digest,
    symbol: u64,
    location: Digest,
    revision: String,
    lines: Vec<Digest>,
    at: Instant,
}
#[derive(Default)]
pub(crate) struct Sessions {
    entries: VecDeque<Entry>,
    relocated: u64,
    repeats: u64,
    patches: u64,
    saved: usize,
}
fn digest(s: &str) -> Digest {
    *blake3::hash(s.as_bytes()).as_bytes()
}
fn scope(root: &str, session: &str) -> Digest {
    digest(&format!("{root}\0{session}"))
}

// LCS over at most 300 lines. Coordinates refer to the unchanged base.
fn edits(old: &[Digest], new: &[Digest], lines: &[&str]) -> Vec<Value> {
    let mut lcs = vec![vec![0u16; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            lcs[i][j] = if old[i] == new[j] {
                1 + lcs[i + 1][j + 1]
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = vec![];
    while i < old.len() || j < new.len() {
        if i < old.len() && j < new.len() && old[i] == new[j] {
            i += 1;
            j += 1;
            continue;
        }
        let (start, from) = (i, j);
        while (i < old.len() || j < new.len())
            && !(i < old.len() && j < new.len() && old[i] == new[j])
        {
            if j == new.len() || (i < old.len() && lcs[i + 1][j] >= lcs[i][j + 1]) {
                i += 1
            } else {
                j += 1
            }
        }
        out.push(json!({"line":start+1,"delete":i-start,"insert":&lines[from..j]}));
    }
    out.reverse();
    out
}
impl Sessions {
    pub(crate) fn expire(&mut self) {
        while self
            .entries
            .front()
            .is_some_and(|e| e.at.elapsed() >= Duration::from_secs(1800))
        {
            self.entries.pop_front();
        }
    }
    pub(crate) fn stats(&self) -> Value {
        json!({"relocated":self.relocated,"unchanged":self.repeats,"patches":self.patches,"saved":self.saved})
    }
    pub(crate) fn respond(
        &mut self,
        tok: &Tokenizer,
        a: &Value,
        mut v: Value,
        budget: usize,
        verified: bool,
    ) -> String {
        let regular = bounded(tok, v.clone(), budget);
        let Some(session) = a["session_id"]
            .as_str()
            .filter(|s| !s.trim().is_empty() && s.len() <= 128)
        else {
            return regular;
        };
        let Some(root) = a["root"].as_str() else {
            return regular;
        };
        let scope = scope(root, session);
        self.expire();
        if a["reset_session"] == true {
            self.entries.retain(|e| e.scope != scope);
        }
        let node = if v["primary"].is_object() {
            &v["primary"]
        } else {
            &v["symbol"]
        };
        let Some(id) = node["id"].as_u64() else {
            return regular;
        };
        let Some(source) = v["source"]
            .as_str()
            .filter(|s| !s.is_empty() && s.chars().count() < 24000)
        else {
            return regular;
        };
        let lines: Vec<_> = source.split('\n').collect();
        if lines.len() > 300
            || node["end"]
                .as_u64()
                .zip(node["line"].as_u64())
                .is_some_and(|(end, start)| end.saturating_sub(start) >= 300)
        {
            return regular;
        }
        let hashes: Vec<_> = lines.iter().map(|line| digest(line)).collect();
        let revision = blake3::hash(source.as_bytes()).to_hex()[..20].to_string();
        // Inserting an earlier function changes the ordinal in the graph ID.
        // Reuse across IDs only for byte-identical text at the same file/name.
        let location = digest(&json!([node["file"], node["name"]]).to_string());
        let base = self.entries.iter().rev().find(|e| {
            e.scope == scope
                && a["known_revision"].as_str() == Some(&e.revision)
                && (e.symbol == id
                    || (verified
                        && node["file"].is_string()
                        && node["name"].is_string()
                        && e.location == location
                        && e.lines == hashes))
        });
        let mut candidate = v.clone();
        let mut change = None;
        if let Some(base) = base
            && a["format"] != "full"
            && a["force_source"] != true
        {
            candidate.as_object_mut().unwrap().remove("source");
            // The signature can contain the entire implementation of a one-line function.
            for field in ["primary", "symbol"] {
                if let Some(obj) = candidate.get_mut(field).and_then(Value::as_object_mut) {
                    obj.remove("signature");
                }
            }
            candidate["revision"] = json!(revision);
            if hashes == base.lines {
                candidate["unchanged"] = json!(true);
            } else {
                candidate["base_revision"] = json!(base.revision);
                candidate["edits"] = json!(edits(&base.lines, &hashes, &lines));
            }
            let encoded = candidate.to_string();
            let cost = count(tok, &encoded);
            let original = count(tok, &regular);
            if cost <= budget && cost < original {
                change = Some((encoded, hashes == base.lines, original - cost));
            }
        }
        // Never register a clipped response or a patch that did not fit.
        let reduced = change.is_some();
        let mut response = if let Some((encoded, same, saved)) = change {
            if base.is_some_and(|e| e.symbol != id) {
                self.relocated += 1;
            }
            self.saved += saved;
            if same {
                self.repeats += 1
            } else {
                self.patches += 1
            }
            encoded
        } else {
            v["revision"] = json!(revision);
            let encoded = v.to_string();
            if count(tok, &encoded) > budget {
                return regular;
            }
            encoded
        };
        self.entries
            .retain(|e| !(e.scope == scope && e.symbol == id && e.revision == revision));
        if self.entries.len() >= 512 {
            self.entries.pop_front();
        }
        self.entries.push_back(Entry {
            scope,
            symbol: id,
            location,
            revision,
            lines: hashes,
            at: Instant::now(),
        });
        // Prefer an unseen test or direct call over repeating a prior source.
        let next = v["dependencies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["type"] != "contains")
            .filter_map(|r| Some((r, r["node"]["id"].as_u64()?)))
            .filter(|(_, id)| {
                !self
                    .entries
                    .iter()
                    .any(|e| e.scope == scope && e.symbol == *id)
            })
            .min_by_key(|(r, _)| {
                (
                    r["node"]["test"] != true,
                    r["depth"].as_u64(),
                    r["type"] == "possible_call",
                )
            });
        if let Some((_, id)) = next {
            let mut enriched: Value = serde_json::from_str(&response).unwrap();
            enriched["next_symbol"] = json!(id);
            let encoded = enriched.to_string();
            let cost = count(tok, &encoded);
            if cost <= budget && (!reduced || cost < count(tok, &regular)) {
                if reduced {
                    self.saved = self
                        .saved
                        .saturating_sub(cost.saturating_sub(count(tok, &response)));
                }
                response = encoded;
            }
        }
        response
    }
}

#[test]
fn patch_roundtrip() {
    for (old, new) in [
        ("a\nb\nc\nd", "z\na\nb\nd\ne"),
        ("a\na\nb", "a\nb\na"),
        ("one", ""),
        ("", "one\ntwo"),
        ("a\nb", "a\nb"),
        ("α\nβ\nγ", "α\n漢字\nγ"),
    ] {
        let mut actual: Vec<_> = old.split('\n').map(str::to_owned).collect();
        let target: Vec<_> = new.split('\n').collect();
        let hashes = |s: &str| s.split('\n').map(digest).collect::<Vec<_>>();
        for edit in edits(&hashes(old), &hashes(new), &target) {
            let start = edit["line"].as_u64().unwrap() as usize - 1;
            let end = start + edit["delete"].as_u64().unwrap() as usize;
            actual.splice(
                start..end,
                edit["insert"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|x| x.as_str().unwrap().to_owned()),
            );
        }
        assert_eq!(actual.join("\n"), new);
    }
}

#[test]
fn isolation_and_expiry() {
    assert_ne!(scope("/one", "chat"), scope("/two", "chat"));
    assert_ne!(scope("/one", "chat"), scope("/one", "other"));
    let mut store = Sessions::default();
    store.entries.push_back(Entry {
        scope: scope("/one", "chat"),
        symbol: 1,
        location: [0; 32],
        revision: "old".into(),
        lines: vec![],
        at: Instant::now() - Duration::from_secs(1801),
    });
    store.expire();
    assert!(store.entries.is_empty());
}
