"""Export the current native source and test inputs without touching the Git index."""
import argparse
import hashlib
from pathlib import Path
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]


def export(output):
    paths = ["Cargo.lock", "Cargo.toml", "LICENSE.md", "docs/7_INTERFACE.md",
             "engine/Cargo.toml", "bench/nvme-bench/Cargo.toml", "bench/nvme-bench/src/main.rs",
             "scripts/windows-dev-env.ps1", "scripts/package-native.py",
             "scripts/export-native.py", "scripts/native-source.md"]
    for pattern in ("engine/src/**/*.rs", "engine/examples/**/*.rs", "engine/tests/**/*.rs",
                    "examples/*.json", "harness/tests/fixtures/*.jsonl"):
        paths.extend(p.relative_to(ROOT).as_posix() for p in ROOT.glob(pattern))
    sources = {name: ROOT/name for name in paths}
    sources["README.md"] = ROOT/"scripts/native-source.md"
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as work:
        archive = Path(work)/"source.zip"
        with zipfile.ZipFile(archive, "w") as bundle:
            for name, path in sorted(sources.items()):
                if not path.resolve().is_relative_to(ROOT):
                    raise ValueError(name)
                info = zipfile.ZipInfo("flashdb-source/"+name)
                info.create_system = 3
                info.external_attr = 0o100644 << 16
                bundle.writestr(info, path.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        dest = output/f"flashdb-source-{digest[:12]}.zip"
        archive.replace(dest)
        print(digest, dest)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT/"target/native")
    export(parser.parse_args().output)
