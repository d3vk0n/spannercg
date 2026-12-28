"""Offline checks for the Codex experiment. No model or Atlas service required."""
import json
import runpy
import tempfile
import unittest
from pathlib import Path

bench = runpy.run_path(str(Path(__file__).with_name('agent-ab.py')))


class Experiment(unittest.TestCase):
    def test_blind_inputs_exclude_locations_and_answers(self):
        batch = [('hidden_path', 'hidden_symbol', 'hidden_good', 'hidden_bad', 'A symptom')]
        for mode in ('auto', 'eager', 'files', 'mcp'):
            issues, prompt, requests = bench['assignment'](batch, mode, True, '/fixture')
            self.assertEqual(issues, ['A symptom'])
            self.assertNotIn('hidden_', prompt + json.dumps(requests))
            if mode in ('auto', 'files'):
                self.assertEqual(requests, [])
            else:
                self.assertEqual(requests[0]['q'], 'fix A symptom')
                self.assertEqual(requests[0].get('explore'), False if mode == 'mcp' else None)
            self.assertEqual('Choose retrieval' in prompt, mode == 'auto')

    def test_fixtures(self):
        cases = bench['cases']
        self.assertEqual(len(cases), 40)
        for i in range(0, 40, 10):
            self.assertEqual(len({case[0] for case in cases[i:i+10]}), 10)
        for module, _, good, bad, _ in cases:
            source = (bench['base'] / 'src' / (module+'.rs')).read_text()
            self.assertEqual(source.count(good), 1, module)
            self.assertNotEqual(good, bad)

    def test_paired_results(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp)/'paired'
            a = dict(mode='auto', issues=['bug'], valid=True, blind=True, calls=0,
                     exact=1, mismatches=[], seconds=1, cost_usd=None,
                     usage=dict(input_tokens=20, cached_input_tokens=15, output_tokens=3))
            b = dict(a, mode='mcp', calls=1)
            path.write_text('\n'.join(map(json.dumps, [a,b])))
            totals = bench['summarize'](path)
            self.assertEqual(totals['auto']['calls'], 0)
            self.assertEqual(totals['auto']['uncached_input'], 5)
            self.assertIsNone(totals['auto']['cost_usd'])
            for rows in ([a], [a,b,b], [a,dict(b, valid=False)],
                         [a,b,dict(a, blind=False),dict(b, blind=False)]):
                path.write_text('\n'.join(map(json.dumps, rows)))
                with self.assertRaises(ValueError):
                    bench['summarize'](path)


if __name__ == '__main__':
    unittest.main()
