"""Audit existing observations only; never an engine performance run."""
import hashlib
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "harness"))
from flashdb_harness import baseline_0b as b0
from flashdb_harness.cold_0b import window_records

results = []
paths = sorted((ROOT / ".scratch/82-controlled-m1/runs").glob("b*/rung-*/windows-flashdb-declared.jsonl"))
paths += [ROOT / ".scratch/89-m3b-paired-200/runs/invalid-2026-10-27/p1-declared.out"]
for path in paths:
    raw = path.read_bytes()
    lines = raw.decode("utf-8").splitlines()
    json_lines = [line for line in lines if line.startswith("{")]
    first = json.loads(json_lines[0])
    normalized = "completed_delta" in first
    rows = b0.saved_window_rows(json_lines, 1000) if normalized else window_records(lines, 1000)
    counters = ("bytes_written", "compaction_bytes", "index_output_bytes", "bytes_read")
    missing = sorted({key for row in rows for key in counters
                      if row.get("regions") is None or key in row.get("missing_region_counters", [])
                      or any(region.get(key) is None for region in row.get("regions", {}).values())})
    kpi = b0.flashdb_kpi(rows, ingest={"payload_bytes": 1}, cpu={}, rss_peak_bytes=None,
                        instance_bytes=None, recovery_s=None, windows_file=str(path.relative_to(ROOT)))
    results.append(dict(source=path.relative_to(ROOT).as_posix(), sha256=hashlib.sha256(raw).hexdigest(),
                        dialect="saved normalized" if normalized else "raw driver",
                        invalid=any(line.startswith("# INVALID") for line in lines),
                        windows=len(rows), missing_counters=missing,
                        write_bytes=kpi["write_bytes"], read_bytes=kpi["read_bytes"],
                        caveat="No trace ingest replay: ratio denominator placeholder 1; do not cite write_amp."))
print(json.dumps(results, indent=2))
