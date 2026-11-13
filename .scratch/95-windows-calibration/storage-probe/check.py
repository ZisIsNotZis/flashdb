"""Owned child kill/reopen proof; no timing or RSS claim without instruments."""
import json
import pathlib
import subprocess
import tempfile
import time

here = pathlib.Path(__file__).resolve().parent
exe = here / "target/release/flashdb-storage-probe.exe"
with tempfile.TemporaryDirectory(prefix="flashdb-component-probe-") as directory:
    path = pathlib.Path(directory) / "data.redb"
    started = time.perf_counter()
    child = subprocess.Popen([str(exe), str(path), "write"], stdout=subprocess.PIPE,
                             stderr=subprocess.PIPE, text=True)
    try:
        assert child.stdout.readline().strip() == "ACK 16384"
        duplicate = subprocess.run([str(exe), str(path)], capture_output=True, text=True, timeout=30)
        assert duplicate.returncode != 0, "second writer must be refused"
        child.kill()
        child.communicate(timeout=30)
        recovery = time.perf_counter()
        check = subprocess.run([str(exe), str(path)], capture_output=True, text=True, timeout=60)
        assert check.returncode == 0, check.stderr
        result = {"rows": 16384, "payload_bytes": 33554432, "cache_bytes": 8388608,
                  "child_exit": child.returncode, "exclusive_writer": True,
                  "unclean_reopen": check.stdout.strip(), "verified": True,
                  "verification_seconds_including_scan": time.perf_counter() - recovery,
                  "total_seconds_including_writes": time.perf_counter() - started,
                  "timing_valid_for_performance_comparison": False}
        (here / "result.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
        print(json.dumps(result))
    finally:
        if child.poll() is None:
            child.kill()
            child.communicate(timeout=30)
