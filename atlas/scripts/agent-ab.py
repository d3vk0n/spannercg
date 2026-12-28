"""Run paired Codex repair tasks on disposable Atlas sources. Uses Codex quota."""
import argparse
import difflib
import json
import os
import runpy
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

bench = runpy.run_path(str(Path(__file__).with_name('route-bench.py')))
base, binary = bench['base'], bench['binary']
cases = [line.split('|') for line in Path(__file__).with_name('agent-cases.txt').read_text().splitlines()]


def tree(folder):
    return {p.relative_to(folder): p.read_bytes() for p in folder.rglob('*') if p.is_file()}


def policy():
    text = (base / 'plugin/skills/atlas-code/SKILL.md').read_text()
    return next(p for p in text.split('\n\n') if p.startswith('Choose retrieval'))


def assignment(batch, mode, blind, root):
    """Build the complete model-visible task without exposing the repair key."""
    issues = [issue if blind else f'{module}::{symbol}: {issue}'
              for module, symbol, _, _, issue in batch]
    prompt = ('Repair each regression in this Rust source-only fixture. Minimal edits only, '
              'no formatting, tests or build manifest. Check edits before finishing.\n'
              + '\n'.join(issues))
    requests = []
    if blind and mode == 'auto':
        prompt += '\n'+policy()+' Indexed root: '+str(root)
    elif mode != 'files':
        for case in batch:
            request = dict(root=str(root), q='fix '+(case[4] if blind else case[1]))
            if mode == 'mcp':
                request['explore'] = False
            requests.append(request)
        prompt += ('\nFirst call Atlas get_task_context once per issue using these exact argument objects: '
                   + json.dumps(requests))
    return issues, prompt, requests


def run(batch, mode, blind=False, source=None):
    with tempfile.TemporaryDirectory() as tmp:
        home = Path(tmp).resolve()
        root = home / 'client'
        shutil.copytree(source or base / 'src', root / 'src')
        expected = tree(root / 'src')
        if len({case[0] for case in batch}) != len(batch):
            raise ValueError('Use at most one mutation per file in a batch')
        issues, prompt, requests = assignment(batch, mode, blind, root)
        for module, symbol, good, bad, _ in batch:
            file = root / 'src' / (module + '.rs')
            original = file.read_text()
            if original.count(good) != 1:
                raise ValueError(f'Update stale fixture {module} {symbol}')
            file.write_text(original.replace(good, bad))
        subprocess.run(['git', 'init', '-q'], cwd=root, check=True)
        port = bench['free_port']()
        env = dict(ATLAS_HOME=str(home), ATLAS_PORT=str(port), ATLAS_PORTABLE='1')
        (home / 'models').symlink_to(Path.home() / '.local/share/atlas/models')
        (home / 'projects.txt').write_text(str(root)+'\n')
        (home / 'settings.json').write_text(json.dumps(dict(
            profile='balanced', experimental=True, team=False, model='e5')))
        cmd = ['codex', 'exec', '--ignore-user-config', '--ephemeral', '--json',
               '--sandbox', 'workspace-write', '-c', 'model_reasoning_effort="low"']
        if blind:
            cmd.extend(['-c', 'project_doc_max_bytes=0'])
        if mode != 'files':
            config = dict(command=str(binary), args=['mcp'], env=env,
                          enabled_tools=['get_task_context','get_symbol','get_impact','trace_flow'])
            for k, v in config.items():
                if k == 'env':
                    for key, value in v.items():
                        cmd.extend(['-c', f'mcp_servers.atlas.env.{key}={json.dumps(value)}'])
                else:
                    cmd.extend(['-c', f'mcp_servers.atlas.{k}={json.dumps(v)}'])
        with subprocess.Popen([binary], env={**os.environ, **env}, stdout=subprocess.DEVNULL,
                              stderr=subprocess.DEVNULL) as service:
            try:
                bench['wait_ready'](home, port, service)
                start = time.monotonic()
                result = subprocess.run(cmd+[prompt], cwd=root, capture_output=True,
                                        text=True, timeout=300)
            finally:
                service.kill()
        events = [json.loads(line) for line in result.stdout.splitlines() if line.strip()]
        turns = [e for e in events if e['type'] == 'turn.completed']
        if result.returncode or len(turns) != 1:
            raise RuntimeError([e.get('message','')[:240] for e in events if e['type']=='error'][-1:] or result.stderr[-350:])
        calls = [e['item'] for e in events if e['type']=='item.completed'
                 and e['item']['type']=='mcp_tool_call']
        received = [c.get('arguments') for c in calls if c.get('tool') == 'get_task_context'
                    and c.get('status') == 'completed' and not (c.get('result') or {}).get('isError')]
        valid = (all(r in received for r in requests) if mode != 'files' else not calls)
        if blind and mode == 'auto':
            valid = all(c.get('arguments', {}).get('root') == str(root) for c in calls)
        actual = tree(root / 'src')
        changed = sorted(str(k) for k in expected.keys() | actual.keys() if actual.get(k) != expected.get(k))
        passed = sum(module+'.rs' not in changed for module, *_ in batch)
        usage = turns[0]['usage']
        # Only record differing line numbers, never tool output or agent messages.
        differences = {}
        for name in changed:
            path = Path(name)
            old = expected.get(path,b'').splitlines()
            new = actual.get(path,b'').splitlines()
            differences[name] = [[i+1, j, b-a] for op,i,j,a,b in
                                 difflib.SequenceMatcher(None, old, new, autojunk=False).get_opcodes()
                                 if op != 'equal']
        return dict(blind=blind, calls=len(calls), errors=sum(
                    c.get('status') != 'completed' or bool((c.get('result') or {}).get('isError'))
                    for c in calls), differences=differences, issues=issues, mode=mode, valid=valid, exact=passed, mismatches=changed,
                    usage=usage, cost_usd=usage.get('cost_usd'), seconds=round(time.monotonic()-start,1))


def summarize(path):
    """Compare only complete, matched series. Cached input is part of total input."""
    groups = {}
    for line in path.read_text().splitlines():
        row = json.loads(line)
        key = (row.get('blind',False), *row['issues'])
        modes = groups.setdefault(key, {})
        if not row['valid'] or row['mode'] in modes:
            raise ValueError(f"Invalid or duplicate run: {row['mode']} / {key[1]}")
        modes[row['mode']] = row
    if not groups:
        raise ValueError('No completed series')
    if len({key[0] for key in groups}) != 1:
        raise ValueError('Cannot combine blind and named tasks')
    expected = set(next(iter(groups.values())))
    if not {'mcp', 'auto'} <= expected or any(set(g) != expected for g in groups.values()):
        raise ValueError('Unpaired series')
    totals = {}
    for mode in sorted(expected):
        rows = [g[mode] for g in groups.values()]
        usage = {k: sum(row['usage'][k] for row in rows)
                 for k in ('input_tokens', 'cached_input_tokens', 'output_tokens')}
        costs = [row['cost_usd'] for row in rows]
        totals[mode] = dict(calls=sum(r['calls'] for r in rows) if all('calls' in r for r in rows) else None,
                            errors=sum(r['errors'] for r in rows) if all('errors' in r for r in rows) else None,
                            series=len(rows), tasks=sum(len(row['issues']) for row in rows),
                            exact=sum(row['exact'] for row in rows),
                            mismatches=[f for row in rows for f in row['mismatches']],
                            **usage, uncached_input=usage['input_tokens']-usage['cached_input_tokens'],
                            seconds=round(sum(row['seconds'] for row in rows), 1),
                            cost_usd=sum(costs) if None not in costs else None)
    return totals


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--count', type=int, default=1, choices=range(1,len(cases)+1))
    parser.add_argument('--files', action='store_true')
    parser.add_argument('--batch', type=int, default=1, choices=[1, 2, 5, 10])
    parser.add_argument('--start', type=int, default=0, choices=range(len(cases)))
    parser.add_argument('--summary', type=Path, help='Read a paired JSONL file without running agents')
    parser.add_argument('--blind', action='store_true', help='Only disclose behavior to the agent and MCP')
    parser.add_argument('--eager', action='store_true', help='Compare mandatory auto routing too')
    parser.add_argument('--fixture', type=Path, default=base/'src',
                        help='Directory containing clean Rust sources for all arms')
    options = parser.parse_args()
    if options.summary:
        print(json.dumps(summarize(options.summary), indent=2))
        raise SystemExit
    modes = ['mcp','auto'] + (['files'] if options.files else [])
    if options.eager:
        if not options.blind:
            parser.error('--eager requires --blind')
        modes.append('eager')
    with tempfile.TemporaryDirectory() as frozen:
        source = Path(frozen) / 'src'
        shutil.copytree(options.fixture, source)
        for start in range(options.start, min(len(cases),options.start+options.count), options.batch):
            case = cases[start:min(start+options.batch, options.start+options.count)]
            i = start // options.batch
            offset = i % len(modes)
            for mode in modes[offset:]+modes[:offset]:
                print(json.dumps(run(case, mode, options.blind, source)), flush=True)
