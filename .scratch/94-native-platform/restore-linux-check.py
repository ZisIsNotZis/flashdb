"""Install only the pinned Linux standard library for compile checks on Windows.

No Linux runtime, VM, linker, service or performance claim is provided.
"""
import importlib.util
import os
from pathlib import Path
import subprocess
import sys
import tomllib

path = Path(__file__).with_name('restore-rust.py')
spec = importlib.util.spec_from_file_location('restore_rust', path)
restore = importlib.util.module_from_spec(spec)
spec.loader.exec_module(restore)
root = restore.ROOT
manifest = tomllib.loads((root/'rustup/toolchains/1.99.1-x86_64-pc-windows-gnu/lib/rustlib/multirust-channel-manifest.toml').read_text(encoding='utf-8'))
entry = manifest['pkg']['rust-std']['target']['x86_64-unknown-linux-gnu']
restore.fetch(entry['xz_url'], root/'rustup/downloads'/entry['xz_hash'], entry['xz_hash'])
if '--fetch-only' not in sys.argv:
    env = dict(os.environ, RUSTUP_HOME=str(root/'rustup'), CARGO_HOME=str(root/'cargo'))
    subprocess.run([str(root/'cargo/bin/rustup.exe'), 'target', 'add', '--toolchain', '1.99.1-x86_64-pc-windows-gnu', 'x86_64-unknown-linux-gnu'], env=env, check=True)
print('Linux std verified; this is not a Linux runtime or performance result', flush=True)
