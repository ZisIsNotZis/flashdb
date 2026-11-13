"""Restore only the official static Linux standard-library target to user tools."""
import importlib.util,os,pathlib,subprocess,tomllib
import truststore
truststore.inject_into_ssl()
repo=pathlib.Path(__file__).resolve().parents[2]
spec=importlib.util.spec_from_file_location('restore_rust',repo/'.scratch/94-native-platform/restore-rust.py');restore=importlib.util.module_from_spec(spec);spec.loader.exec_module(restore)
with restore.open_url('https://static.rust-lang.org/dist/2026-10-15/channel-rust-stable.toml') as response:manifest=tomllib.loads(response.read().decode())
assert manifest['pkg']['rust']['version'].startswith('1.99.1')
entry=manifest['pkg']['rust-std']['target']['x86_64-unknown-linux-musl']
downloads=restore.ROOT/'rustup/downloads';downloads.mkdir(exist_ok=True)
restore.fetch(entry['xz_url'],downloads/entry['xz_hash'],entry['xz_hash'])
env=dict(os.environ,RUSTUP_HOME=str(restore.ROOT/'rustup'),CARGO_HOME=str(restore.ROOT/'cargo'))
subprocess.run([str(restore.ROOT/'cargo/bin/rustup.exe'),'target','add','--toolchain','1.99.1-x86_64-pc-windows-gnu','x86_64-unknown-linux-musl'],env=env,check=True,timeout=180,creationflags=subprocess.CREATE_NO_WINDOW)
print('verified user-local Linux musl target ready')
