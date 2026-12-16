import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


class DeliveryChecks(unittest.TestCase):
    def test_failed_proofs_stop_before_source_lookup(self):
        script = Path(__file__).resolve().parents[2] / "scripts/package-verified.py"
        with tempfile.TemporaryDirectory() as tmp:
            win, linux = Path(tmp)/"win.json", Path(tmp)/"linux.json"
            linux.write_text(json.dumps(dict(exit_code=0, failed=1, inputs_unchanged=True,
                                             static_elf_executables=True)))
            for code, platform in [(1, "Windows"), (0, "Linux")]:
                win.write_text(json.dumps(dict(exit_code=code, source_unchanged=True,
                                               canonical_sources={})))
                for flags in [[], ["-O"]]:
                    with self.subTest(platform=platform, flags=flags):
                        run = subprocess.run([sys.executable, *flags, script, "--windows-build",
                                              win, "--linux-proof", linux], capture_output=True,
                                             text=True, timeout=15)
                        self.assertNotEqual(run.returncode, 0)
                        self.assertIn(f"package-verified: invalid {platform} proof", run.stderr)

    def test_native_source_round_trip_includes_build_and_test_inputs(self):
        import zipfile
        root = Path(__file__).resolve().parents[2]
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            def export(tree):
                subprocess.run([sys.executable, "-O", tree/"scripts/export-native.py",
                                "--output", out], check=True, capture_output=True, timeout=60)
                archive, = out.glob("*.zip")
                return archive.read_bytes()
            original = export(root)
            archive, = out.glob("*.zip")
            with zipfile.ZipFile(archive) as z:
                files = set(z.namelist())
                self.assertEqual(len(files), len(z.namelist()))
                for name in ["engine/src/model/candidates.rs", "examples/place-order-summary.json",
                             "harness/tests/fixtures/mixed_seed42_20.jsonl", "scripts/package-native.py"]:
                    self.assertIn("flashdb-source/"+name, files)
                self.assertFalse(any("/target/" in name or "/.scratch/" in name for name in files))
                z.extractall(out)
            self.assertEqual(export(out/"flashdb-source"), original)
