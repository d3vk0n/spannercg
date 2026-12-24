"""Offline regression benchmark. Pass a binary and a fixed Atlas source tree."""
import argparse, json, os, shutil, socket, statistics, subprocess, tempfile, time
from pathlib import Path

cases = """
query memory source fuse
atomic last_ident metadata routes_where shard summary schedule sync scan adjacent reset_vectors callable language_smoke
validate pending roots settings status manage ignored
selected encode embed count fit bounded
words bm25 relevance lexical_updates
project note lookup compact_context_is_bounded_and_excludes_source
catalog_assets_are_pinned progress parts
tools proxy record accumulate savings_preserve_history_and_isolate_projects
digest configure_agent runtime assets
""".split()
assert len(cases) == 50
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
parser.add_argument("tree", type=Path, nargs="?", default=Path("."))
parser.add_argument("--models", type=Path, default=Path.home()/".local/share/atlas/models")
parser.add_argument("--model", default="e5")
parser.add_argument("--mode", default="balanced")
parser.add_argument("--cache", type=int, default=32)
parser.add_argument("--experiment", action="store_true", help="Compare balanced search replies with lossless tables")
args = parser.parse_args()
if args.experiment and args.mode != "balanced":
    parser.error("--experiment requires balanced mode")

def invoke(name, **params):
    request = dict(jsonrpc="2.0", id=1, method="tools/call",
                   params=dict(name=name, arguments=dict(root=str(root), **params)))
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(60)
        sock.connect(str(home/"atlas.sock"))
        sock.sendall(json.dumps(request).encode()+b"\n")
        result = json.load(sock.makefile())["result"]
    assert not result["isError"], result
    return json.loads(result["content"][0]["text"])

def compare_search():
    for tool in ("search_code", "semantic_search"):
        changed = 0
        for i, q in enumerate(cases):
            params = dict(q=q, token_budget=[250, 1000, 2500][i % 3])
            baseline = invoke(tool, format="balanced", **params)
            result = invoke(tool, **params)
            if isinstance(result, dict) and "columns" in result:
                changed += 1
                assert all(len(row) == len(result["columns"]) for row in result["rows"])
                rows = [dict(zip(result["columns"], row)) for row in result["rows"]]
                result = dict(items=rows, truncated=True) if result.get("truncated") else rows
            assert baseline == result, (tool, q)
        for _ in range(100):
            metrics = json.loads((home/"metrics.json").read_text())
            stats = metrics.get(tool, {}).get("experiment", {})
            if stats.get("calls") == len(cases):
                break
            time.sleep(.05)
        assert stats["calls"] == len(cases) and stats["changed"] == changed
        assert stats["before"] >= stats["after"]
        assert metrics[tool]["tokens"] == stats["before"] + stats["after"]
        print(json.dumps(dict(tool=tool, **stats)))

def run():
    for _ in range(600):
        if (home/"atlas.sock").exists(): break
        if proc.poll() is not None: raise RuntimeError("startup failed")
        time.sleep(.05)
    time.sleep(10)
    # Prime every query before measuring immediate repeats.
    times, misses, first = [], [], []
    for i, name in enumerate(cases):
        q = ["где находится ", "where is ", "объясни ", "explain ", "fix "][i%5]+name
        start = time.perf_counter()
        invoke("get_task_context", q=q)
        first.append((time.perf_counter()-start)*1000)
        start = time.perf_counter()
        result = invoke("get_task_context", q=q)
        times.append((time.perf_counter()-start)*1000)
        hits = [result.get("primary", result), *result.get("alternatives", [])]
        if name not in [h.get("name") for h in hits[:5]]: misses.append(name)
    for _ in range(100):
        if (home/"metrics.json").exists():
            stats = json.loads((home/"metrics.json").read_text()).get("get_task_context", {})
            if stats.get("calls")==2*len(cases): break
        time.sleep(.05)
    else: raise RuntimeError("metrics not flushed")
    print(json.dumps(dict(cases=len(cases), top5=len(cases)-len(misses), misses=misses,
          mean_tokens=round(stats["tokens"]/stats["calls"],1),
          first_ms=round(statistics.median(first),2),repeat_ms=round(statistics.median(times),2),
          repeat_p95_ms=round(sorted(times)[47],2)),ensure_ascii=False))

    if args.experiment:
        compare_search()

with tempfile.TemporaryDirectory(prefix="atlas-",dir="/tmp") as tmp:
    home=Path(tmp).resolve()
    root=home/"fixture"
    shutil.copytree(args.tree/"src",root/"src")
    (home/"models").symlink_to(args.models.resolve())
    (home/"projects.txt").write_text(str(root)+"\n")
    (home/"settings.json").write_text(json.dumps(dict(model=args.model,profile=args.mode,cache_mib=args.cache,experimental=args.experiment)))
    proc=subprocess.Popen([args.binary.resolve(),"serve"],env=dict(os.environ,ATLAS_HOME=str(home),ATLAS_PORT="0"))
    try: run()
    finally:
        proc.terminate()
        proc.wait(timeout=10)
