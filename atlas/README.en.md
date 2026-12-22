# Atlas 0.4.1 · Local code graph for DeepSeek Harness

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

If you already have the native archive, run these commands from its directory.

```sh
tar -xzf atlas-0.4.1-darwin-arm64.tar.gz
./atlas install
```

For the darwin-arm64 npm archive, use Node.js 22.19+ and npm.

```sh
npx --yes --package=./dsh-atlas-local-0.4.1.tgz atlas install
```

Both commands install the standalone service. Choose one installation method. Models download separately.

## Automatic context and skills

- **atlas-code** sends the first 2,000 characters of a new text request to the local service. For a registered project, the Desktop hook adds up to five references with paths, line numbers, names and IDs. The agent can request source and saved decisions through MCP tools. If Atlas times out or is unavailable, the request continues without extra context.
- **atlas-review** instructs the agent to check affected callers and tests. The agent decides which tools to invoke.

Standalone mode writes skills under `$DSH_HOME/skills`, manages sections in `AGENTS.md` and connects the `agent/pre-step` adapter when the Desktop profile exists. You can remove either skill in the dashboard.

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

Use `install --no-dsh` to skip Harness setup. Codex and Claude Code require their CLI on the service PATH.

To upgrade from 0.4.0, run `./atlas update` from the new native archive and restart Harness. For source builds, run `./target/release/atlas-local update` after rebuilding. Bundle users should update through Harness. Version 0.4.1 sends requests directly to Rust over a local socket and computes E5 and Jina query embeddings in parallel.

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

### Local change analysis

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
node scripts/plugin-smoke.mjs dist/dsh-atlas-local-0.4.1.tgz
```

For the Unix persistence test, run `target/release/atlas-local assets` before `cargo test --release --locked`. The [packaging workflow](../.github/workflows/atlas.yml) targets macOS and Linux on arm64/x64 and Windows on x64. Only macOS arm64 has been verified locally. See [catalog.rs](src/catalog.rs), [setup.rs](src/setup.rs) and [assets.sha256](assets.sha256) for asset versions and checksums.
