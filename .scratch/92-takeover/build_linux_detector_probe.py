"""Prepare stdlib-only Linux correctness probe from unchanged production AST.
No VM execution or shared resource changes happen here.
"""
import ast
import hashlib
from pathlib import Path

root = Path(__file__).resolve().parents[2]
source_path = root / 'harness/flashdb_harness/baseline_0b.py'
source = source_path.read_text(encoding='utf-8')
nodes = ast.parse(source).body
wanted = []
for node in nodes:
    if isinstance(node, ast.FunctionDef) and node.name == '_concurrent_work':
        wanted.append(ast.get_source_segment(source, node))
    if isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id == 'CONCURRENT_WORK_PATTERNS' for t in node.targets):
        wanted.append(ast.get_source_segment(source, node))
assert len(wanted) == 2
prefix = '''import json, os, subprocess, sys, time
from pathlib import Path
'''
suffix = '''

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
'''
probe = prefix + 'SOURCE_SHA256 = ' + repr(hashlib.sha256(source_path.read_bytes()).hexdigest()) + '\n\n' + '\n\n'.join(wanted) + suffix
out = root / '.scratch/92-takeover/linux_detector_probe.py'
out.write_text(probe, encoding='utf-8')
print(out)
print('probe_sha256=' + hashlib.sha256(out.read_bytes()).hexdigest())
