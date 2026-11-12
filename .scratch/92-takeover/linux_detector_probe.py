import json, os, subprocess, sys, time
from pathlib import Path
SOURCE_SHA256 = '009101f1267f3de0f025f303ffb0bc5036161698f6a3ef83f63af778e9c99543'

CONCURRENT_WORK_PATTERNS = ("cargo", "rustc", "flashdb-scale", "seed-inventory", "baseline_0b")

def _concurrent_work() -> list[dict]:
    """Processes that would invalidate the measured phase (builds, extra harnesses, seed jobs).

    The desktop applications (firefox, gnome-shell, the `pi` agent) are NOT on this list: an arm is
    compared only against itself and its paired arms within one machine state, so a steady desktop
    load is a controlled condition, while a compiler, a second harness or a seed job is not.
    """
    found = []
    try:
        done = subprocess.run(["ps", "-eo", "pid=,ppid=,stat=,args="], capture_output=True,
                              text=True, timeout=10)
    except (OSError, subprocess.SubprocessError):
        return found
    # This process and its ANCESTORS are the instrument itself (the harness, the runner's payload,
    # the orchestrating shell). Everything else that matches is a second job on the box.
    own = set()
    pid = os.getpid()
    while pid and pid not in own:
        own.add(pid)
        try:
            stat = Path(f"/proc/{pid}/stat").read_text()
            pid = int(stat.rsplit(")", 1)[1].split()[1])
        except (OSError, IndexError, ValueError):
            break
    for line in done.stdout.splitlines():
        parts = line.split(None, 3)
        if len(parts) < 4:
            continue
        if parts[2].startswith("Z") or int(parts[0]) in own:
            continue
        args = parts[3]
        for pattern in CONCURRENT_WORK_PATTERNS:
            if pattern in args:
                found.append({"pid": int(parts[0]), "pattern": pattern, "args": args[:160]})
                break
    return found

def main():
    report = {"scope": "Linux process detector correctness only; no performance claim",
              "source_sha256": SOURCE_SHA256, "python": sys.version,
              "platform": sys.platform}
    ps = subprocess.run(["ps", "-eo", "pid=,ppid=,stat=,args="], capture_output=True,
                        text=True, timeout=10)
    report["ps_returncode"] = ps.returncode
    report["ps_stderr"] = ps.stderr[:1000]
    if ps.returncode:
        report["result"] = "unsupported ps instrument; detector cannot be trusted on this guest"
        print(json.dumps(report, sort_keys=True))
        return 3
    probe = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(20)",
                              "flashdb-scale-probe"])
    try:
        for _ in range(10):
            rows = _concurrent_work()
            matching = [row for row in rows if row["pid"] == probe.pid]
            if matching:
                report["probe_detected"] = matching
                report["self_excluded"] = all(row["pid"] != os.getpid() for row in rows)
                report["result"] = "pass" if report["self_excluded"] else "fail self exclusion"
                print(json.dumps(report, sort_keys=True))
                return 0 if report["self_excluded"] else 1
            time.sleep(0.1)
        report["result"] = "fail: live probe was not detected"
        print(json.dumps(report, sort_keys=True))
        return 1
    finally:
        probe.terminate()
        try:
            probe.wait(timeout=5)
        except subprocess.TimeoutExpired:
            probe.kill()
            probe.wait()

if __name__ == "__main__":
    raise SystemExit(main())
