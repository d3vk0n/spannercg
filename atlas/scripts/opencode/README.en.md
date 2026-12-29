# OpenCode on Windows

These scripts connect Atlas to OpenCode and keep the local service available on Windows. `atlas connect` currently supports `dsh`, `codex`, `claude` and `cursor`; OpenCode reads MCP servers from `~/.config/opencode/opencode.json` and skills from `~/.agents/skills`.

## Files

- `atlas-mcp-launch.cjs` — MCP stdio launcher. Checks `http://127.0.0.1:17843/health`, starts `atlas-local serve` detached and hidden when needed, waits up to 20 seconds, then runs `atlas-local mcp`.
- `atlas-watchdog.vbs` — hidden logon watchdog for the Startup folder. Pings `/health` every 30 seconds and starts `serve` if it is down. When `ATLAS_WORKSPACE` is set, it runs `atlas-auto-register.cjs` every ~10 minutes.
- `atlas-auto-register.cjs` — scans one or more workspace folders (up to two levels, so `repo/` and `ci/repo/` both work) and runs `atlas init` for Git repositories missing from `projects.txt`.

## Setup

1. Install Atlas without DeepSeek Harness:

   ```powershell
   .\atlas.exe install --no-dsh
   ```

   If the installer reports `Access is denied` from `schtasks`, the binary and assets are already installed; only the Task Scheduler logon entry failed. Use the Startup folder watchdog below.

2. Copy the three scripts into `%USERPROFILE%\.local\share\atlas\`.

3. From an Atlas source checkout, copy the skills into the folder OpenCode reads:

   ```powershell
   xcopy /E /I atlas\plugin\skills\atlas-code "$env:USERPROFILE\.agents\skills\atlas-code"
   xcopy /E /I atlas\plugin\skills\atlas-review "$env:USERPROFILE\.agents\skills\atlas-review"
   ```

   Enable `atlas-code` and `atlas-review` in the Atlas dashboard (**Skills**), or through the local API:

   ```sh
   curl -X POST http://127.0.0.1:17843/manage \
     -H "X-Atlas: manage" -H "Origin: http://127.0.0.1:17843" \
     -H "Content-Type: application/json" \
     -d '{"op":"skill","skill":"atlas-code","enable":true}'
   ```

   Repeat with `atlas-review`. Enabling skills writes the managed skill files under `~/.dsh`, which is what `skills::status()` checks.

4. Add the MCP server to `%USERPROFILE%\.config\opencode\opencode.json` under `mcp.servers`:

   ```json
   "atlas": {
     "type": "local",
     "command": [
       "node",
       "C:\\Users\\<user>\\.local\\share\\atlas\\atlas-mcp-launch.cjs"
     ],
     "codemode": false
   }
   ```

   Disable other code-graph MCP servers (for example `codegraph`) so the model does not choose between two overlapping tool sets.

5. Optional logon watchdog: copy `atlas-watchdog.vbs` into `%APPDATA%\Microsoft\Windows\Start Menu\Programs\Startup` and point it at the workspace:

   ```powershell
   setx ATLAS_WORKSPACE "D:\path\to\workspace"
   ```

   If `node` is not on `PATH` at logon, set `ATLAS_NODE` to the full `node.exe` path. `ATLAS_HOME`, `ATLAS_EXE` and `ATLAS_PROJECTS` override default paths when needed.

6. Open a new OpenCode session. `atlas_projects` should list the indexed roots.

## Freshness and limitations

- The service watches every registered root with `notify` (450 ms debounce) and runs a full rescan every 5 minutes; on startup it calls `sync` for each root. Edits, branch switches and pulls made by you or your tools update the index automatically, and embeddings are rebuilt in the background.
- Atlas does not run `git fetch` or `git pull` itself: the index reflects the current working tree.
- OpenCode gets MCP tools and the `atlas-code` / `atlas-review` skills, but not the automatic pre-step context injection (that hook exists for DeepSeek Harness, Codex and Claude Code).
