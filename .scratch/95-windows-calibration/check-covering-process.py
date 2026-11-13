"""Resource and crash proof on data larger than the configured pager cache.

This is not a database capacity comparison: OS cache and other load are uncontrolled.
"""
import hashlib
import json
import pathlib
import subprocess
import tempfile
import threading
import time

import psutil

repo = pathlib.Path(__file__).resolve().parents[2]
exe = repo / "target/release/flashdb-session.exe"
create = repo / "target/release/flashdb-db.exe"
record = pathlib.Path(__file__).with_name("covering-process.json")
flags = subprocess.CREATE_NO_WINDOW | subprocess.BELOW_NORMAL_PRIORITY_CLASS
peaks = {"rss": 0, "private": 0}
samples = []


def start(path):
    return subprocess.Popen([str(exe), str(path)], stdin=subprocess.PIPE,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                            encoding="utf-8", creationflags=flags, bufsize=1)


def command(child, request):
    child.stdin.write(json.dumps(request, separators=(",", ":")) + "\n")
    child.stdin.flush()
    response = child.stdout.readline()
    if not response:
        raise RuntimeError(child.stderr.read())
    response = json.loads(response)
    assert response["ok"], response
    return response["result"]


def monitor(child, stop):
    process = psutil.Process(child.pid)
    while not stop.wait(.05):
        try:
            memory = process.memory_info()
            peaks["rss"] = max(peaks["rss"], memory.rss)
            peaks["private"] = max(peaks["private"], memory.private)
        except psutil.NoSuchProcess:
            break


def terminate(child):
    if child.poll() is None:
        child.kill()
    child.communicate(timeout=30)


with tempfile.TemporaryDirectory(prefix="flashdb-covering-process-", dir=record.parent) as tmp:
    root = pathlib.Path(tmp)
    schema = {"version": 1, "entities": {"Row": {"fields": {
        "n": {"type": "integer"}, "group": {"type": "integer"},
        "payload": {"type": "text"}}, "unique": {"n": ["n"]}}}}
    schema_file = root / "schema.json"
    schema_file.write_text(json.dumps(schema), encoding="utf-8")
    path = root / "instance"
    subprocess.run([str(create), "create-btree", str(path), str(schema_file)],
                   capture_output=True, text=True, check=True, timeout=60,
                   creationflags=flags)
    query = {"version": 1, "blocks": {"q": {"find": {"entity": "Row",
        "where": {"group": {"value": 7}}, "select": ["n"],
        "order_by": ["n"], "limit": 1000}}}}
    child = start(path)
    watchdog = threading.Timer(600, lambda: child.kill() if child.poll() is None else None)
    watchdog.daemon = True
    watchdog.start()
    stop = threading.Event()
    watcher = threading.Thread(target=monitor, args=(child, stop), daemon=True)
    watcher.start()
    try:
        # ~65 MiB payload, twice the explicit 32 MiB page cache. Input staging
        # is bounded to 16 requests of eight rows; it never holds the dataset.
        total = 16384
        for base in range(0, total, 128):
            batch = []
            for offset in range(0, 128, 8):
                batch.append({"mutations": [{"op": "insert", "entity": "Row", "row": {
                    "n": n, "group": n % 256, "payload": "x" * 4096}}
                    for n in range(base + offset, base + offset + 8)]})
            result = command(child, {"op": "batch", "requests": batch})
            assert all(r["main"]["status"] == "committed" for r in result["requests"])
        expected = [{"n": n} for n in range(total) if n % 256 == 7]
        for _ in range(3):
            assert command(child, {"op": "read", "request": query})["blocks"]["q"] == expected
        before_crash = command(child, {"op": "inspect"})
        assert before_crash["physical"]["building"] == 1, before_crash
        terminate(child)  # kill with a partial persisted physical build
        stop.set()
        watcher.join(timeout=5)
        child = start(path)
        stop = threading.Event()
        watcher = threading.Thread(target=monitor, args=(child, stop), daemon=True)
        watcher.start()
        after_crash = command(child, {"op": "inspect"})
        assert after_crash["physical"]["building"] == 1
        # Every step stops at either the row cap or byte cap. Large source rows
        # therefore need more than total/128 steps; derive a conservative bound
        # from both limits instead of assuming the row cap is always active.
        max_steps = ((total + 127) // 128
                     + (total * (4096 + 512) + 256 * 1024 - 1) // (256 * 1024) + 16)
        previous_rows = 0
        for _ in range(max_steps):
            result = command(child, {"op": "read", "request": query})
            assert result["blocks"]["q"] == expected
            samples.append(result["work"]["q"])
            state = command(child, {"op": "inspect"})["physical"]
            assert 0 <= state["rows_built"] - previous_rows <= 128
            previous_rows = state["rows_built"]
            if result["work"]["q"]["access_path"] == "learned_covering":
                break
        else:
            raise AssertionError("bounded incremental build did not complete")
        # Keep the existing index current while changing matching and unrelated
        # rows, then kill after acknowledgement to verify coupled durability.
        change = {"mutations": [
            {"op": "delete_one", "entity": "Row", "where": {"n": 7}},
            {"op": "replace_one", "entity": "Row", "where": {"n": 8},
             "row": {"n": 8, "group": 7, "payload": "changed"}},
            {"op": "insert", "entity": "Row", "row": {
                "n": total, "group": 7, "payload": "late"}}]}
        result = command(child, {"op": "atomic", "request": change})
        assert result["main"]["status"] == "committed"
        expected = sorted([r for r in expected if r["n"] != 7] + [{"n": 8}, {"n": total}], key=lambda r: r["n"])
        terminate(child)
        stop.set()
        watcher.join(timeout=5)
        child = start(path)
        recovered = command(child, {"op": "read", "request": query})
        assert recovered["blocks"]["q"] == expected
        assert recovered["work"]["q"]["access_path"] == "learned_covering"
        final = command(child, {"op": "inspect"})
        assert final["physical"]["charged_bytes"] <= final["physical"]["budget_bytes"]
        assert peaks["private"] < 256 * 1024 * 1024, peaks
        outcome = {"scope": "native Windows correctness and bounded configured-cache exercise",
                   "goal_complete": False, "performance_claim": False,
                   "rows_seeded": total, "payload_bytes_seeded": total * 4096,
                   "page_cache_bytes": 32 * 1024 * 1024, "peak_process_bytes": peaks,
                   "partial_build_survived_kill": True, "maintained_projection_survived_kill": True,
                   "work_first_after_crash": samples[0], "work_last_before_mutation": samples[-1],
                   "recovered_work": recovered["work"], "final": final,
                   "executable_sha256": hashlib.sha256(exe.read_bytes()).hexdigest(),
                   "source_sha256": hashlib.sha256(pathlib.Path(__file__).read_bytes()).hexdigest()}
        record.write_text(json.dumps(outcome, indent=2), encoding="utf-8")
        print(json.dumps({"verified": True, "peak_process_bytes": peaks}))
    finally:
        watchdog.cancel()
        stop.set()
        terminate(child)
        watcher.join(timeout=5)
