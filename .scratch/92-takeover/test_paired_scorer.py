"""Contract regressions. Synthetic reducer outputs test the gate, not engine performance."""
import importlib.util
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch
import sys

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location('paired_scorer', Path(os.environ.get('PAIRED_SCORER_UNDER_TEST', str(ROOT / '.scratch/89-m3b-paired-200/score-pair.py'))))
scorer = importlib.util.module_from_spec(spec)
spec.loader.exec_module(scorer)

class PairedGateTests(unittest.TestCase):
    def test_historical_invalid_is_rejected_before_reduction(self):
        p = ROOT / '.scratch/89-m3b-paired-200/runs/invalid-2026-10-27/p1-declared.out'
        with self.assertRaisesRegex(ValueError, 'INVALID'):
            scorer.load_arm(p)

    def test_start_gate_fail_closed(self):
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / 'arm.out'
            for start in ('', '# loadavg at start: 2.0', '# loadavg at start: nan', '# loadavg at start: inf', '# loadavg at start: -1', '# loadavg at start: garbage'):
                with self.subTest(start=start):
                    p.write_text(start + '\n{}\n', encoding='utf-8')
                    with self.assertRaisesRegex(ValueError, 'loadavg'):
                        scorer.load_arm(p)

    def test_wrong_rung_rejected_and_valid_arm_unchanged(self):
        with tempfile.TemporaryDirectory() as td:
            p = Path(td) / 'arm.out'
            p.write_text('# loadavg at start: 0.5\n{}\n', encoding='utf-8')
            with patch.object(scorer, 'window_records', return_value=[{}]):
                with patch.object(scorer, 'summarize_curve', return_value=[{'offered_rps': 100}]):
                    with self.assertRaisesRegex(ValueError, '200 rps'):
                        scorer.load_arm(p)
                with patch.object(scorer, 'summarize_curve', return_value=[{'offered_rps': 200}]):
                    self.assertEqual(scorer.load_arm(p)['offered_rps'], 200)

    def test_partial_campaign_cannot_meet_clause(self):
        with tempfile.TemporaryDirectory() as td:
            for arm in ('declared', 'indexed'):
                (Path(td) / f'p1-{arm}.out').touch()
            with patch.object(scorer, 'load_arm', return_value={}), patch.object(sys, 'argv', ['score-pair.py', td]):
                self.assertEqual(scorer.main(), 3)

    def test_five_pairs_keep_existing_met_and_falsified_verdicts(self):
        with tempfile.TemporaryDirectory() as td:
            for n in range(1, 6):
                for arm in ('declared', 'indexed'):
                    (Path(td) / f'p{n}-{arm}.out').touch()
            def arm_row(p):
                return dict(achieved_rps=200, lag_ceiling_rejected_windows=0, windows_seen=20,
                            sustained=True, sustained_primary=('declared' in p.name or indexed), loadavg_start='0.5')
            for indexed, expected in ((True, 0), (False, 1)):
                with patch.object(scorer, 'load_arm', side_effect=arm_row), patch.object(sys, 'argv', ['score-pair.py', td]):
                    self.assertEqual(scorer.main(), expected)

if __name__ == '__main__':
    unittest.main()
