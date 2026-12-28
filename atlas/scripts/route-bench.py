"""Measure MCP, Explore, Code Mode and automatic routing on Atlas sources.

Run after `cargo build` on Unix.  The default sample is the original three
functions (nine tasks).  --wide uses 15 functions (45 tasks) and also reports
how many references each mode actually returned.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time
import urllib.request

base = Path(__file__).resolve().parents[1]
binary = base / 'target/debug/atlas-local'

CORE = ['accumulate', 'edits', 'test_path']
WIDE = [
    'accumulate', 'edits', 'test_path', 'respond', 'automatic',
    'update', 'manage', 'settings', 'query_inner', 'indexed_text',
    'edit', 'hook', 'write', 'replace', 'fuse',
]


def free_port():
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        return sock.getsockname()[1]


def wait_ready(home, port, service):
    for _ in range(600):
        if (home / 'atlas.sock').exists():
            break
        assert service.poll() is None, 'Atlas stopped during startup'
        time.sleep(.1)
    else:
        raise AssertionError('Atlas socket did not appear')
    status_url = 'http://127.0.0.1:%d/status' % port
    for _ in range(1200):
        assert service.poll() is None, 'Atlas stopped while indexing'
        try:
            with urllib.request.urlopen(status_url, timeout=1) as response:
                status = json.load(response)
            if status['ready'] and status['performance']['pending'] == 0:
                # Let one loop iteration persist completed vectors and clear caches.
                time.sleep(.3)
                return
        except (OSError, ValueError, KeyError):
            pass
        time.sleep(.2)
    raise AssertionError('Atlas did not finish indexing in time')


def compare(root, env, names):
    def call(tool, **args):
        msg = dict(id=1, method='tools/call', params=dict(name=tool, arguments=dict(
            root=str(root), token_budget=6000, **args)))
        reply = subprocess.check_output([binary, 'mcp'], input=json.dumps(msg)+'\n',
                                        text=True, env=env, timeout=60)
        result = json.loads(reply)['result']
        text = result['content'][0]['text']
        assert not result['isError'], text
        return json.loads(text), text

    totals = {}

    def price(result):
        return call('count_tokens', text=result[1])[0]['tokens']

    def account(task, mode, calls, good, total):
        row = totals.setdefault(task, {}).setdefault(
            mode, dict(tokens=0, calls=0, good=0, total=0))
        row['tokens'] += sum(price(result) for result in calls)
        row['calls'] += len(calls)
        row['good'] += good
        row['total'] += total

    def top_five(result):
        hits = [result[0].get('primary') or {}] + result[0].get('alternatives', [])
        return {h.get('id') for h in hits[:5]}

    known = {
        'accumulate': {'record', 'savings_preserve_history_and_isolate_projects'},
        'edits': {'respond', 'patch_roundtrip'},
        'test_path': {'impact', 'query_inner'},
    }

    for name in names:
        hits = call('search_code', q=name, format='balanced')[0]
        symbol, = [h for h in hits if h['name'] == name]
        target = symbol['id']

        locate = call('get_task_context', q='where is '+name)
        ordinary = call('get_task_context', q='where is '+name, explore=False)
        find_auto = target in top_five(locate)
        find_ordinary = target in top_five(ordinary)
        account('locate', 'mcp', [ordinary], int(find_ordinary), 1)
        account('locate', 'auto', [locate], int(find_auto), 1)
        print(name, 'locate MCP/auto', locate[0].get('primary', {}).get('name'),
              ordinary[0].get('primary', {}).get('name'),
              'top5', find_ordinary, find_auto, flush=True)

        impact = call('get_impact', id=target, depth=1)
        explore = call('get_task_context', id=target, explore=True, depth=1)
        code = call('atlas_code', id=target, steps=['callers'])
        auto = call('get_task_context', q='Кто вызывает '+name+'?')
        expected = {e['node']['id'] for e in impact[0]['links']}
        code_ids = {row[0] for row in code[0]['rows']}
        auto_ids = {row[0] for row in auto[0]['rows']}
        if name in known:
            assert known[name] <= {e['node']['name'] for e in impact[0]['links']}, impact
        assert expected and not impact[0].get('truncated')
        assert expected == code_ids == auto_ids
        assert auto[0] == code[0]
        refs = {r['id'] for k in ('callers', 'tests') for r in explore[0].get(k, [])}
        missing = expected - refs
        account('callers', 'mcp', [impact], len(expected), len(expected))
        account('callers', 'explore', [explore], len(expected & refs), len(expected))
        account('callers', 'code', [code], len(expected & code_ids), len(expected))
        account('callers', 'auto', [auto], len(expected & auto_ids), len(expected))
        print(name, 'callers', [e['node']['name'] for e in impact[0]['links']],
              'missing Explore', len(missing), 'limited', explore[0].get('graph_limited'),
              'tokens MCP/Explore/Code/auto', *[
                  price(result) for result in [impact, explore, code, auto]], flush=True)

        source = call('get_symbol', id=target)
        flow = call('trace_flow', id=target, depth=1)
        out = call('atlas_code', id=target, steps=['callees'])
        change = call('get_task_context', id=target, q='refactor '+name)
        wanted = {e['node']['id'] for e in flow[0]['links']}
        out_ids = {row[0] for row in out[0]['rows']}
        assert not flow[0].get('truncated') and not out[0].get('truncated')
        assert wanted == out_ids
        assert expected == {row[0] for row in code[0]['rows']}
        for context in [explore, change]:
            assert context[0]['source'] == source[0]['source']
        wanted_all = expected | wanted
        got = {
            r['id'] for k in ('callers', 'tests') for r in explore[0].get(k, [])
        } | {e['node']['id'] for e in explore[0].get('dependencies', [])}
        got_change = {
            r['id'] for k in ('callers', 'tests') for r in change[0].get(k, [])
        } | {e['node']['id'] for e in change[0].get('dependencies', [])}
        source_ok = all(
            context[0]['source'] == source[0]['source'] for context in [explore, change])
        account('both', 'mcp', [source, impact, flow],
                len(wanted_all) if source_ok else 0, len(wanted_all))
        account('both', 'explore', [explore],
                len(wanted_all & got) if source_ok else 0, len(wanted_all))
        account('both', 'code', [source, code, out],
                len(wanted_all) if source_ok else 0, len(wanted_all))
        account('both', 'auto', [change],
                len(wanted_all & got_change) if source_ok else 0, len(wanted_all))
        print(name, 'source + direct calls both ways MCP/Explore/Code/auto',
              *[
                  sum(price(r) for r in group)
                  for group in ([source, impact, flow], [explore],
                                [source, code, out], [change])],
              'links', len(wanted_all & got), '/', len(wanted_all), flush=True)

    print('\nSUMMARY tokens calls coverage')
    for task in ('locate', 'callers', 'both'):
        for mode in ('mcp', 'explore', 'code', 'auto'):
            row = totals.get(task, {}).get(mode)
            if row:
                coverage = (100.0 * row['good'] / row['total']) if row['total'] else 0
                print('%-8s %-8s tokens=%-6d calls=%-3d coverage=%d/%d (%.1f%%)' % (
                    task, mode, row['tokens'], row['calls'],
                    row['good'], row['total'], coverage))
    print('SUMMARY_JSON ' + json.dumps(totals, sort_keys=True))


def main():
    with tempfile.TemporaryDirectory() as tmp:
        parser = argparse.ArgumentParser(description=__doc__)
        parser.add_argument('--wide', action='store_true', help='15 functions, 45 tasks')
        args = parser.parse_args()
        names = WIDE if args.wide else CORE
        home = Path(tmp).resolve()
        root = home / 'client'
        shutil.copytree(base / 'src', root / 'src')
        (home / 'models').symlink_to(Path.home() / '.local/share/atlas/models')
        (home / 'projects.txt').write_text(str(root)+'\n')
        (home / 'settings.json').write_text(json.dumps(dict(
            profile='balanced', experimental=True, team=False)))
        port = free_port()
        env = dict(os.environ, ATLAS_HOME=str(home), ATLAS_PORT=str(port),
                   ATLAS_PORTABLE='1')
        service = subprocess.Popen([binary], env=env)
        try:
            wait_ready(home, port, service)
            compare(root, env, names)
        finally:
            service.kill()
            service.wait()


if __name__ == '__main__':
    main()
