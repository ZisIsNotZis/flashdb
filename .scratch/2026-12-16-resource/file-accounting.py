"""Isolate Linux /proc/self/io accounting on privately created scratch files."""
import json
import os
from pathlib import Path
import tempfile


def counters():
    return {k.rstrip(':'): int(v) for k,v in
            (line.split() for line in Path('/proc/self/io').read_text().splitlines())}


block = b'x' * 8192
for size in (8192, 65536, 1048576, 16777216):
    with tempfile.TemporaryFile(dir=Path.home()/'.cache') as f:
        os.write(f.fileno(), b'z' * size)
        os.fdatasync(f.fileno())
        for sync_every in (1, 16):
            start = counters()
            for i in range(32):
                if os.pwrite(f.fileno(), block, 0) != len(block):
                    raise IOError("short write")
                if (i+1) % sync_every == 0:
                    os.fdatasync(f.fileno())
            end = counters()
            print(json.dumps(dict(size=size, sync_every=sync_every,
                                  wchar=end['wchar']-start['wchar'],
                                  write_bytes=end['write_bytes']-start['write_bytes'])))
