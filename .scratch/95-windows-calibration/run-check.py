"""Run an owned check with durable raw output and exact source fingerprints."""
import hashlib
import json
import pathlib
import re
import subprocess
import sys
import time
import os
import ctypes

repo = pathlib.Path(__file__).resolve().parents[2]
label, *command = sys.argv[1:]
if not re.fullmatch(r"[a-z0-9-]+", label) or not command:
    raise SystemExit("usage: run-check.py <label> <command...>")
root = pathlib.Path(__file__).parent
runner_digest = hashlib.sha256(pathlib.Path(__file__).read_bytes()).hexdigest()
output_paths = {(root/(label+suffix)).resolve() for suffix in (".json",".out")}
for part in command:
    if part.lower().endswith((".py",".ps1",".json",".jsonl",".toml",".lock",".out")) and pathlib.Path(part).resolve() in output_paths:
        raise SystemExit("input path collides with check output; use distinct input and record names")
def sources(canonical=False):
    paths = sorted(set([*repo.glob("engine/**/*.rs"), *repo.glob("bench/**/*.rs"), *repo.glob("examples/**/*.json"),
                        repo / "Cargo.lock", repo / "Cargo.toml", repo / "engine/Cargo.toml", pathlib.Path(__file__).resolve()]))
    paths=sorted(set(paths+[pathlib.Path(part).resolve() for part in command if part.lower().endswith((".py",".ps1",".json",".jsonl",".toml",".lock")) and pathlib.Path(part).is_file() and pathlib.Path(part).resolve().is_relative_to(repo)]))
    if any("pytest" in part or part.endswith(".py") for part in command):
        paths=sorted(set(paths+[*(p for p in repo.glob("harness/**/*.py") if ".venv" not in p.parts),repo/"harness/pyproject.toml",repo/"harness/uv.lock"]+
            [pathlib.Path(part).resolve() for part in command if part.endswith(".py") and pathlib.Path(part).is_file() and pathlib.Path(part).resolve().is_relative_to(repo)]))
    if "--manifest-path" in command:
        manifest=pathlib.Path(command[command.index("--manifest-path")+1]).resolve()
        if manifest.is_relative_to(repo):
            paths=sorted(set(paths+[manifest,*manifest.parent.glob("src/**/*.rs"),
                *manifest.parent.glob("Cargo.lock")]))
    return {str(p.relative_to(repo)): hashlib.sha256(p.read_bytes().replace(b"\r\n",b"\n") if canonical else p.read_bytes()).hexdigest() for p in paths}


before = sources()
canonical_before = sources(canonical=True)
# Microsoft QueryIdleProcessorCycleTime: only a relative single-group idle sample.
# https://learn.microsoft.com/windows/win32/api/realtimeapiset/nf-realtimeapiset-queryidleprocessorcycletime
idle_delta=None
if command[0].lower() in ("cargo","cargo.exe","powershell.exe") and (os.cpu_count() or 65)<=64:
    try:
        idle_kernel=ctypes.WinDLL("kernel32",use_last_error=True)
        idle_kernel.QueryIdleProcessorCycleTime.argtypes=[ctypes.POINTER(ctypes.c_ulong),ctypes.POINTER(ctypes.c_ulonglong)]
        def idle_cycles():
            values=(ctypes.c_ulonglong*64)()
            length=ctypes.c_ulong(ctypes.sizeof(values))
            if not idle_kernel.QueryIdleProcessorCycleTime(ctypes.byref(length),values):
                raise ctypes.WinError(ctypes.get_last_error())
            return list(values)
        first=idle_cycles();time.sleep(0.1);second=idle_cycles()
        idle_delta=[max(0,b-a) for a,b in zip(first,second)]
    except (AttributeError,OSError):
        idle_delta=None
started = time.time()
with (root / (label + ".out")).open("wb") as output:
    child = subprocess.Popen(command, cwd=repo, stdout=output, stderr=subprocess.STDOUT,
                             creationflags=subprocess.CREATE_NO_WINDOW | subprocess.BELOW_NORMAL_PRIORITY_CLASS)
    affinity=None
    if command[0].lower() in ("cargo","cargo.exe","powershell.exe"):
        # Restrict only this owned compilation/check tree, not the user or DB
        # performance processes. Children inherit it; no system affinity changes.
        kernel=ctypes.WinDLL("kernel32",use_last_error=True)
        kernel.GetProcessAffinityMask.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_size_t),ctypes.POINTER(ctypes.c_size_t)]
        kernel.SetProcessAffinityMask.argtypes=[ctypes.c_void_p,ctypes.c_size_t]
        process_mask,system_mask=ctypes.c_size_t(),ctypes.c_size_t()
        if kernel.GetProcessAffinityMask(int(child._handle),ctypes.byref(process_mask),ctypes.byref(system_mask)):
            bits=[1<<i for i in range(64) if process_mask.value&(1<<i)]
            chosen=sorted(bits,key=lambda bit:(idle_delta[bit.bit_length()-1],bit),reverse=True)[:2] if idle_delta is not None else bits[-2:]
            affinity=sum(chosen)
            if not kernel.SetProcessAffinityMask(int(child._handle),affinity):
                affinity=None
    try:
        status = child.wait(timeout=1200)
    except subprocess.TimeoutExpired:
        status=124
    finally:
        if child.poll() is None:
            # This PID still belongs to our live Popen. End only its owned tree.
            subprocess.run(["taskkill","/PID",str(child.pid),"/T","/F"],
                capture_output=True,timeout=30,creationflags=subprocess.CREATE_NO_WINDOW)
            if child.poll() is None:child.kill()
            child.wait(timeout=30)
after = sources()
raw = (root / (label + ".out")).read_bytes()
groups = re.findall(rb"test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed", raw)
result = {"command": command, "runner_sha256":runner_digest, "exit_code": status, "compile_affinity_mask":affinity,"started_epoch": started,
          "finished_epoch": time.time(), "source_unchanged": before == after,
          "sources": before, "canonical_sources":canonical_before,
          "source_canonicalization":"CRLF to LF for clean-checkout comparison; unchanged guard still uses raw bytes",
          "log_sha256": hashlib.sha256(raw).hexdigest(),
          "passed": sum(int(p) for p, _ in groups) if groups else None,
          "failed": sum(int(f) for _, f in groups) if groups else None,
          "groups": len(groups), "goal_complete": False}
(root / (label + ".json")).write_text(json.dumps(result, indent=2), encoding="utf-8")
print(json.dumps({k: v for k, v in result.items() if k not in ("sources","canonical_sources")}))
raise SystemExit(status if status else 0 if before == after else 1)
