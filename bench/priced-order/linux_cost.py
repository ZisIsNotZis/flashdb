"""Endpoint observations for a private local Linux trial, outside call timers."""
import ctypes
import mmap
import os
from pathlib import Path
import time


def file_stats(paths):
    """Count resident pages of benchmark-owned files without reading their contents."""
    mincore = ctypes.CDLL(None, use_errno=True).mincore
    mincore.argtypes = [ctypes.c_void_p, ctypes.c_size_t, ctypes.c_void_p]
    size = allocated = resident = 0
    for path in paths:
        if not path.is_file():
            continue
        with path.open("rb") as f:
            st = os.fstat(f.fileno())
            if not st.st_size:
                continue
            size += st.st_size
            allocated += st.st_blocks * 512
            pages = (st.st_size + mmap.PAGESIZE - 1) // mmap.PAGESIZE
            vec = (ctypes.c_ubyte * pages)()
            with mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_COPY) as mapping:
                address = ctypes.addressof(ctypes.c_char.from_buffer(mapping))
                if mincore(address, st.st_size, vec):
                    raise OSError(ctypes.get_errno(), str(path))
                resident += sum(x & 1 for x in vec) * mmap.PAGESIZE
    return dict(logical=size, allocated=allocated, resident=resident)


def process(pid):
    proc = Path("/proc")/str(pid)
    pss = next(int(line.split()[1])*1024 for line in (proc/"smaps_rollup").read_text().splitlines()
               if line.startswith("Pss:"))
    io = {k.rstrip(":"): int(v) for k,v in
          (line.split() for line in (proc/"io").read_text().splitlines())}
    tasks = {p.name: int((p/"schedstat").read_text().split()[0]) for p in (proc/"task").iterdir()}
    return dict(pss=pss, tasks=tasks, write_bytes=io["write_bytes"], read_bytes=io["read_bytes"])


class Observation:
    def __init__(self, path, engine, client):
        self.path = path
        self.engine = engine
        if engine == "postgres":
            data = path.parent/"data"
            self.pg = int((data/"postmaster.pid").read_text().splitlines()[0])
            oid = client.execute("SELECT oid FROM pg_database WHERE datname=current_database()").fetchone()[0]
            self.files = {"database": data/"base"/str(oid), "cluster_wal": data/"pg_wal"}
        elif engine == "flashdb":
            self.pid = client.process.pid
            self.files = {"database": path}
        else:
            self.files = {}
        self.initial = self.sample()
        self.start = time.process_time_ns()

    def sample(self):
        if self.engine == "postgres":
            children = Path(f"/proc/{self.pg}/task/{self.pg}/children").read_text().split()
            pids = [self.pg, *map(int, children)]
        elif self.engine == "flashdb":
            pids = [self.pid]
        else:
            pids = []
        server = {pid: process(pid) for pid in pids}
        files = {k: file_stats(root.rglob("*")) for k,root in self.files.items()}
        if self.engine == "sqlite":
            files["database"] = file_stats(self.path.parent.glob(self.path.name+"*"))
        return dict(files=files, server=server, client=process(os.getpid()))

    def finish(self):
        elapsed = time.process_time_ns() - self.start
        final = self.sample()
        before, after = self.initial["server"], final["server"]
        same = before.keys() == after.keys() and all(
            before[p]["tasks"].keys() == after[p]["tasks"].keys() for p in before)
        cpu = sum(sum(a["tasks"].values()) - sum(before[p]["tasks"].values())
                  for p,a in after.items()) if same and after else None
        return dict(initial=self.initial, final=final, client_cpu_ns=elapsed,
                    server_cpu_ns=cpu, stable_tasks=same)
