"""Exercise shell guards without running an engine or touching real experiment files."""
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / '.scratch/89-m3b-paired-200/paired-200.sh'
BASH = shutil.which('bash') or ('C:/Program Files/Git/bin/bash.exe' if Path('C:/Program Files/Git/bin/bash.exe').exists() else None)

@unittest.skipUnless(BASH, 'bash is required')
class ShellGuardTests(unittest.TestCase):
    def test_syntax(self):
        self.assertEqual(subprocess.run([BASH, '-n', str(SCRIPT)], capture_output=True).returncode, 0)

    def test_partial_and_existing_campaign_refused_before_preflight(self):
        with tempfile.TemporaryDirectory() as td:
            script = Path(td) / '.scratch/89-m3b-paired-200/paired-200.sh'
            script.parent.mkdir(parents=True)
            script.write_bytes(SCRIPT.read_bytes())
            run = subprocess.run([BASH, str(script), '--pairs', '1'], capture_output=True, text=True)
            self.assertEqual(run.returncode, 3)
            self.assertIn('exactly five pairs', run.stderr)
            runs = script.parent / 'runs'
            runs.mkdir()
            prior = runs / 'p1-declared.out'
            prior.write_text('preserve me')
            run = subprocess.run([BASH, str(script)], capture_output=True, text=True)
            self.assertEqual(run.returncode, 3)
            self.assertIn('existing campaign file', run.stderr)
            self.assertEqual(prior.read_text(), 'preserve me')

    def test_failed_driver_invalidates_campaign(self):
        source = SCRIPT.read_text(encoding='utf-8')
        segment = source[source.index('        systemd-run --user', source.index('# --- the blocks')):source.index('        echo "# loadavg at end:', source.index('# --- the blocks'))]
        with tempfile.TemporaryDirectory() as td:
            # Execute the actual guard with a failing driver stub, no Linux /proc/cgroup needed.
            code = '''systemd-run() { return 7; }
refuse_run() { echo invalid > invalid-marker; }
say() { echo "$*"; }
SMOKE=0; p=1; variant=declared; out=arm; args=(unused)
''' + segment + '\necho SHOULD_NOT_REACH\n'
            run = subprocess.run([BASH, '-c', code], cwd=td, capture_output=True, text=True)
            self.assertEqual(run.returncode, 3)
            self.assertTrue((Path(td) / 'invalid-marker').exists())
            self.assertIn('# driver exit: 7', (Path(td) / 'arm.out').read_text())
            self.assertNotIn('SHOULD_NOT_REACH', run.stdout)

if __name__ == '__main__':
    unittest.main()
