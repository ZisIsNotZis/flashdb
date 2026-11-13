"""Restore the verified native toolchain to persistent user storage; bounded downloads."""
import concurrent.futures
import ctypes
import hashlib
import os
from pathlib import Path
import subprocess
import tomllib
import urllib.request
import time

ROOT = Path(os.environ['LOCALAPPDATA']) / 'flashdb' / 'tools'
ROOT.mkdir(parents=True, exist_ok=True)
ctypes.windll.kernel32.SetPriorityClass(ctypes.windll.kernel32.GetCurrentProcess(), 0x4000)


def open_url(request):
    for attempt in range(5):
        try:
            return urllib.request.urlopen(request, timeout=20)
        except OSError:
            if attempt == 4:
                raise
            time.sleep(1)


def fetch(url, dest, digest, algorithm="sha256"):
    def checksum(path):
        with path.open("rb") as source:
            return hashlib.file_digest(source, algorithm).hexdigest()
    if dest.exists() and checksum(dest) == digest:
        return
    with open_url(urllib.request.Request(url, headers={'Range': 'bytes=0-0'})) as r:
        if r.status != 206:
            raise RuntimeError('Range download unavailable: ' + url)
        total = int(r.headers['Content-Range'].split('/')[-1])
    chunk = 2 * 1024 * 1024

    def part(task):
        i, start = task
        end = min(total - 1, start + chunk - 1)
        path = dest.with_suffix(dest.suffix + f'.part{i}')
        for _ in range(5):
            have = path.stat().st_size if path.exists() else 0
            if have == end - start + 1:
                return path
            try:
                req = urllib.request.Request(url, headers={'Range': f'bytes={start+have}-{end}'})
                with urllib.request.urlopen(req, timeout=20) as r, path.open('ab') as out:
                    if r.status != 206 or not r.headers['Content-Range'].startswith(f'bytes {start+have}-'):
                        raise RuntimeError('Incorrect content range')
                    while data := r.read(65536):
                        out.write(data)
                        out.flush()
            except (OSError, EOFError):
                continue
        if path.stat().st_size != end - start + 1:
            raise RuntimeError('Incomplete download: ' + str(path))
        return path

    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        paths = list(pool.map(part, enumerate(range(0, total, chunk))))
    with dest.open('wb') as out:
        for path in paths:
            out.write(path.read_bytes())
    if checksum(dest) != digest:
        raise RuntimeError(algorithm + ' mismatch: ' + url)
    print('verified', dest.name, flush=True)


if __name__ == '__main__':
    init_url = 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-gnu/rustup-init.exe'
    with open_url(init_url + '.sha256') as r:
        digest = r.read().decode().split()[0]
    fetch(init_url, ROOT / 'rustup-init.exe', digest)
    manifest_url = 'https://static.rust-lang.org/dist/2026-10-15/channel-rust-stable.toml'
    with open_url(manifest_url) as r:
        manifest = tomllib.loads(r.read().decode())
    target = 'x86_64-pc-windows-gnu'
    downloads = ROOT / 'rustup' / 'downloads'
    downloads.mkdir(parents=True, exist_ok=True)
    for component in ('cargo', 'rust-std', 'rust-mingw', 'rustc'):
        entry = manifest['pkg'][component]['target'][target]
        print('fetching', component, flush=True)
        fetch(entry['xz_url'], downloads / entry['xz_hash'], entry['xz_hash'])
    env = dict(os.environ, RUSTUP_HOME=str(ROOT / 'rustup'), CARGO_HOME=str(ROOT / 'cargo'))
    subprocess.run([str(ROOT / 'rustup-init.exe'), '-y', '--no-modify-path', '--profile', 'minimal',
                    '--default-host', target, '--default-toolchain', '1.99.1'], env=env, check=True)
    print('persistent toolchain ready:', ROOT, flush=True)
