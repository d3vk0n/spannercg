# Atlas 0.9.3 · Local code graph and shared orchestrator for AI agents

[Русский](README.md) · **English**

Atlas helps you find an implementation from a description, trace callers and identify tests that a change might affect. The Rust service stores the index, embeddings and project decisions locally. Your model provider may receive references and code that Harness includes in a conversation. Connect only repositories you trust.

## Install from this repository

You need a Rust toolchain that supports edition 2024 and a C/C++ compiler. Run these commands to build and install the background service.

```sh
git clone https://github.com/d3vk0n/spannercg.git
cd spannercg/atlas
cargo build --release --locked
./target/release/atlas-local install
```

The installer uses curl and tar to download about 160 MiB of assets from Hugging Face and GitHub, including ONNX Runtime. It checks SHA-256 hashes, installs a user service and registers Atlas as an MCP server in DeepSeek Harness. Restart Harness after installation.

## Try your first search

1. Open the [dashboard](http://127.0.0.1:17843/). Choose English in the header. Your browser remembers the setting.
2. In **Projects**, enter the absolute path to the Git repository and click **Add project**. You can also run `atlas init` from the repository root.
3. In **Skills**, enable `atlas-code` if needed. After changing skills, restart Harness and open a new chat in the project.
4. Ask “Where does this project check permissions? Show the callers and suggest tests to run.”

Check **Statistics** for activity. In the graph, search by meaning or symbol name, then click a node to inspect its connections and source. If an agent proposes a repository through `request_project`, verify the path in the dashboard before approving indexing.

## Install from an archive on Apple Silicon

Download the [Atlas release](https://github.com/d3vk0n/spannercg/releases/tag/atlas-0.9.3) for your platform and verify it against SHA256SUMS. For Apple Silicon, run these commands in the download directory.

```sh
tar -xzf atlas-0.9.3-darwin-arm64.tar.gz
./atlas install
```

For the multi-platform npm archive, use Node.js 22.19+ and npm.

```sh
npx --yes --package=./dsh-atlas-local-0.9.3.tgz atlas install
```

Both commands install the standalone service. Choose one installation method. Models download separately.

## Automatic context and skills

- **atlas-code** sends the first 2,000 characters of a new text request to the local service. For a registered project, the Desktop hook adds up to five references with paths, line numbers, names and IDs. The agent can request source and saved decisions through MCP tools. If Atlas times out or is unavailable, the request continues without extra context.
- **atlas-review** instructs the agent to check affected callers and tests. The agent decides which tools to invoke.

Standalone mode writes skills under `$DSH_HOME/skills`, manages sections in `AGENTS.md` and connects the `agent/pre-step` adapter when the Desktop profile exists. You can remove either skill in the dashboard.

## Switch Atlas off

The switch at the top of the dashboard turns off every agent-facing capability at once. With Atlas on, agents see the MCP tools, both skills, automatic context and team routing. With Atlas off, an agent behaves exactly like a stock DeepSeek Harness, Codex or Claude Code client:

| Effect | Behaviour when off |
| --- | --- |
| MCP | `tools/list` is empty, `tools/call` returns a short "Atlas is switched off" error, `initialize` sends no Atlas instructions |
| Harness bundle | the plugin unregisters `atlas-code`, `atlas-review` and its `ctx.mcpManager` entry, and registers them again when you switch Atlas back on |
| Automatic context | the `agent/pre-step` hook injects nothing and no session events are reported |
| Codex and Claude hooks | `atlas prompt-hook` prints nothing, so no extra context reaches the model |
| Team and workflows | `team_task`, `atlas_orchestrate` and card events stay closed |
| Background work | embedding calculation pauses; the index and project memory on disk are untouched |

The state is the marker file `~/.local/share/atlas/.disabled-atlas`, so the service, the Harness plugin and the standalone hooks read one value. A change reaches new agent steps within a few seconds and needs no restart. A client that keeps an old MCP connection still sees its cached tool list, but every call is refused with the explanation, and the list becomes empty on reconnect. Individual skill and team switches remain in Settings; the master switch overrides them.

## Run as a Harness plugin

If your Harness installation supports local bundles, install the matching `.tgz` as a bundle and enable it. The package includes a Cordis patch, skills, a native executable and an MCP adapter. The plugin downloads assets on first use and manages its own process and skills while enabled. An existing global Atlas MCP registration takes precedence.

The package smoke test uses a mock Harness context and real Atlas processes. Loading through the graphical plugin manager still needs verification.

## Manage and update Atlas

On Unix, use `~/.local/bin/atlas` if the command is missing from PATH. On Windows the standalone executable is `%USERPROFILE%\.local\share\atlas\atlas-local.exe`.

| Command | Action |
| --- | --- |
| `atlas dashboard` | Open the local dashboard |
| `atlas init [path]` | Register a Git project |
| `atlas sync [path]` | Rescan a project |
| `atlas remove [path]` | Disconnect a project and keep its data |
| `atlas doctor` | Check assets and service availability |
| `atlas status` | Show projects, settings and statistics |
| `atlas connect codex` | Configure an agent. Options include dsh, cursor, codex and claude |
| `atlas disconnect codex` | Remove the integration |
| `atlas uninstall` | Remove managed integrations and autostart while keeping data |

Use `install --no-dsh` to skip Harness setup. Codex and Claude Code require their CLI on the service PATH. For OpenCode on Windows (MCP launcher, skills, logon watchdog and workspace auto-register), see [scripts/opencode/README.en.md](scripts/opencode/README.en.md).

To upgrade from 0.4.x / 0.5.x, run `./atlas update` from the new native archive and restart Harness. For source builds, run `./target/release/atlas-local update` after rebuilding. Bundle users should update through Harness. Version 0.6.0 sends requests directly to Rust over a local socket and computes E5 and Jina query embeddings in parallel.

## Embedding models

Select a model in **Models**. Atlas verifies downloaded files and runs a test query before switching. The setting applies to all projects. Model files stay on disk and vectors rebuild in the background.

| Model | Approx. size with tokenizer | Dimensions | Suggested use |
| --- | ---: | ---: | --- |
| E5 Base + Jina Code | 439 MiB | 2 × 768 | Combine multilingual and code search |
| [Multilingual E5 Small](https://huggingface.co/Xenova/multilingual-e5-small) | 129 MiB | 384 | Default for multilingual queries |
| [Multilingual E5 Base](https://huggingface.co/Xenova/multilingual-e5-base) | 282 MiB | 768 | Larger multilingual model |
| [Jina Embeddings v2 Base Code](https://huggingface.co/jinaai/jina-embeddings-v2-base-code) | 157 MiB | 768 | English descriptions and code signatures |
| [MiniLM L6 v2](https://huggingface.co/Xenova/all-MiniLM-L6-v2) | 23 MiB | 384 | Small projects and English queries |

Hybrid mode uses reciprocal rank fusion with a constant of 60. The initial E5/Jina weights are 75/25 for queries containing Russian letters and 45/55 otherwise. Evaluate these defaults on your own repository.

Atlas embeds file summaries (path and first 32 declarations), then functions and methods individually. The first run rebuilds older snapshots and needs more disk space and memory. Semantic search combines vector similarity, BM25 over split identifiers and call graph signals. Results may include functions as well as files. Test discovery follows reverse calls and recognizes AST patterns for Rust, JS/TS, Python, Java and Go, with filename heuristics as a fallback.

## Memory, limits and statistics

- **Memory** stores project decisions. Ask the agent to save one explicitly with `remember_decision`. It can retrieve decisions with `get_task_context` and `get_architecture`.
- **Settings** controls exclusions, maximum file size and response budget (64–32,000 tokens). Counts use the DeepSeek V3.2 tokenizer and exclude MCP and chat overhead.
- **Statistics** shows CPU, RAM, active snapshot size, calls, errors and response reductions. MCP metrics are aggregated without logging request text. Token reductions do not measure financial savings.
- [Context savings](http://127.0.0.1:17843/#analytics) compares full and delivered response tokens overall and for the selected project. The percentage shows the share of full response tokens removed by the budget. Earlier records without project IDs and calls without a project only count toward the overall total.

## Storage and troubleshooting

Back up `projects.txt`, `settings.json` and `data/` under `~/.local/share/atlas`, along with the repositories. Decisions live in `data/<path-hash>/architecture.md`. Moving a repository changes its key. Atlas replaces compressed JSON snapshots atomically, verifies them with BLAKE3 at startup and rebuilds damaged caches from source.

Tree-sitter parses JS/JSX, TS/TSX, Python, Rust, Go, Java, C, C++, C#, PHP and Ruby. Atlas reads RPC names from .proto files, respects ignore rules and skips hidden, internal and selected dependency directories. It resolves calls by name, preferring the current file. Verify inferred HTTP, event and RPC links against source. The graph displays up to 150 neighbors and five levels. `review_changes` covers tracked changes relative to HEAD.

## Reusing source in 0.6.0

For `get_symbol` and `get_task_context`, supply a unique per-chat `session_id` of up to 128 bytes. Keep the first `revision` with its complete `source`. On a subsequent read of the same symbol, send that value as `known_revision` only while the source remains available. A session ID alone never confirms visibility. Clients omitting the new fields keep the previous behavior.

- Reuse the base for `unchanged: true`. For `base_revision` and `edits`, verify the base and apply changes in the supplied order. Each `line` is one-based relative to the source snippet. Remove `delete` lines there and insert the lines from `insert`. Edits run bottom to top. Adopt the new `revision` only after reconstructing the text.
- After compaction omit `known_revision` or send `reset_session: true` to clear the session for this project. To reread code use `force_source: true` without `references_only` and with sufficient budget. Explicit `format: "full"` bypasses patches.
- Atlas only substitutes shorter responses. Oversized or clipped snippets cannot become bases. `next_symbol` suggests a related unseen ID for `get_symbol`, favoring tests and nearby calls.
- Up to 512 entries hold line fingerprints in RAM without source copies. Entries are scoped by project, chat and symbol. They expire after 30 minutes idle, a restart or an analytics reset. [Analytics](http://127.0.0.1:17843/#analytics) tracks reuse, patches and response tokens saved since startup. This counter excludes request overhead and first-response metadata.
- Harness skips identical Atlas hints still present in visible messages. Restart Harness or reconnect MCP after updating to refresh the tool schema.

## Context profiles in 0.6.0

Choose a profile in [Settings](http://127.0.0.1:17843/#settings). Existing settings are preserved. Defaults are Balanced and a 32 MiB cache.

| Profile | MCP `format` | Token cap | Alternatives | Depth |
|---|---|---:|---:|---:|
| Economy | `compact` | 1000 | 2 | 1 |
| Balanced | `balanced` | 2500 | 5 | 2 |
| Maximum quality | `full` | 6000 | 10 | 4 |

The smaller of the saved budget and profile cap applies. Override `format`, `depth` or `token_budget` (64–32,000) per MCP call. Alternatives and depth apply to `get_task_context`. For verbose output with source, request `"format":"full"` and set a suitable budget. Explicit `references_only` still takes precedence.

Economy and Balanced apply local English and Russian rules to `get_task_context`. Location queries target 100 tokens of references, caller queries 250 tokens of reverse links, explanations 800, fixes 1500 and refactors 3000, subject to the profile cap. Ambiguous phrases may be misclassified. Compact `search_code` and `semantic_search` group matches by file with `hits` rows of `[rank,id,line,name]`. Select `full` for clients requiring complete node fields.

### Performance and measurement

- The in-memory LRU stores query vectors, rankings and token counts. The 0–512 MiB limit estimates entry sizes. Zero disables caching. Index changes invalidate rankings. Atlas reads source afresh and starts with empty caches.
- A background thread computes embeddings alongside interactive queries. Its extra model uses additional RAM during indexing and unloads after 30 seconds idle. Parsing and snapshot writes remain on the main thread.
- [Analytics](http://127.0.0.1:17843/#analytics) shows cache hits, vector storage, queue length and inference time. Session p95 covers the latest 256 calls per tool. Tool counters flush about every 250 ms. Shutdown may discard the last metrics.
- Set USD per million input tokens for a cost estimate based on prepared versus delivered tokens. Zero hides the estimate. It excludes data skipped during preparation, provider caching and follow-up calls.

On macOS or Linux, build the release binary, install models and run `python3 benchmarks/context.py target/release/atlas-local . --model hybrid`. The benchmark starts an isolated service, copies `src` and exercises 50 queries containing function names. Replace the dot with the same source tree for both versions. Compare `--mode economy|balanced|quality` and `--cache 0`. Results cover response tokens, top-five name recall and socket latency. They do not measure end-to-end agent quality.

## Local change analysis

Call `review_changes` with the absolute Git directory root in `root`. To focus on one file, set `q` to a path substring such as `src/query.rs` and `token_budget` to 2000. Atlas compares the working tree with HEAD, including staged changes. New files appear after `git add`. Renames appear as removal and addition.

- Inspect `symbols` for added and removed declarations, signature edits and body changes. Read the range from `line` to `end` in the working tree or in HEAD for removals. `likely_public` uses language conventions and visibility markers.
- `possible_incompatible` highlights calls to removed targets and potential argument count mismatches. `callers` lists call sites. `related_tests` follows reverse calls up to three hops. Each group includes a count and up to six examples.
- Check `calls_added` and `calls_removed` for changed dependencies. File entries include detected import, HTTP, event and RPC changes. `possible_affected_routes` lists candidate provider endpoints in the same file.
- Verify findings against source. Name matching can confuse overloads, dynamic calls and unrelated methods. Run type checks and tests separately. Watch for `skipped`, `parse_errors`, `partial` and `truncated` flags.

The analysis runs locally without an LLM request. MCP output can expose paths, signatures, names and imports to your model provider. Token cost depends on response size.

The dashboard binds to 127.0.0.1 and can display source to local processes without a password. Keep it off tunnels and reverse proxies. On macOS, check protected folder permissions, port 17843, `atlas doctor` and `~/.local/share/atlas/atlas.log` if indexing fails.

## Build and test

Run from the atlas directory. Packaging requires Node.js.

```sh
cargo build --release --locked
cargo test --release --locked --bin atlas-local
node scripts/pack.mjs
node scripts/plugin-smoke.mjs dist/dsh-atlas-local-0.9.3.tgz
```

For the Unix persistence test, run `target/release/atlas-local assets` before `cargo test --release --locked`. Pass a directory holding `darwin-arm64`, `darwin-x64`, `linux-arm64`, `linux-x64` and `win32-x64.exe` to `node scripts/pack.mjs` to embed all five binaries in the bundle; without an argument the bundle carries the current platform only. Public macOS builds set `RUSTFLAGS="--remap-path-prefix=$HOME/.cargo/registry=/crates --remap-path-prefix=$HOME/.rustup=/rustup --remap-path-prefix=$PWD=/src --remap-path-prefix=$HOME=/home/user"` and finish with `strip -x -S`, so released binaries carry no paths from the build machine — `LC_ALL=C grep -ac "/Users/<login>"` on an unpacked binary must print 0. Linux and Windows are built inside a container, where such paths never appear. The [packaging workflow](../.github/workflows/atlas.yml) builds and tests the same artifacts on native macOS, Linux and Windows runners whenever GitHub Actions is available for the account. Otherwise the release is assembled on one machine: macOS natively, Linux arm64 built and tested inside a `rust:bookworm` container, and Linux x64 plus Windows x64 cross-compiled in the same container. `scripts/publish-release.mjs --tag atlas-<version> --name "Atlas <version>" --body NOTES.md --assets …` creates the release and uploads archives with SHA256SUMS. See [catalog.rs](src/catalog.rs), [setup.rs](src/setup.rs) and [assets.sha256](assets.sha256) for asset versions and checksums.
