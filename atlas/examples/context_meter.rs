// Offline helper for scripts/context-replay.mjs. Only totals go to stdout.
use std::io::{self, BufRead};
fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let path = std::env::args_os().nth(1).ok_or("missing tokenizer path")?;
    let tok = tokenizers::Tokenizer::from_file(path)?;
    let (mut before, mut after) = (0usize, 0usize);
    let mut groups = std::collections::BTreeMap::<String, [usize; 2]>::new();
    for line in io::stdin().lock().lines() {
        let [name, a, b]: [String; 3] = serde_json::from_str(&line?)?;
        let size = tok.encode(a.as_str(), false)?.len();
        before += size;
        let sent = if a == b {
            size
        } else {
            tok.encode(b.as_str(), false)?.len()
        };
        after += sent;
        let group = groups.entry(name).or_default();
        group[0] += size;
        group[1] += sent;
    }
    println!(
        "{}",
        serde_json::json!({"by_tool_before_after":groups,"before":before,"after":after,"saved":before as i64-after as i64})
    );
    Ok(())
}
