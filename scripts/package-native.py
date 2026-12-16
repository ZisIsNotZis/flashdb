"""Build one host package in a fresh target, then test the extracted archive."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
import zipfile

ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ("server-priced-order-schema.json", "server-priced-order-seed.json",
            "server-priced-order.json", "cancel-priced-order.json")


CATALOG = ("place-order-schema.json", "place-order-seed.json", "place-order.json",
           "place-order-summary.json")


def sha(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").hexdigest()


def inventory(root):
    return {p.relative_to(root).as_posix(): sha(p) for p in sorted(root.rglob("*")) if p.is_file()}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def smoke(folder, suffix):
    def run(binary, *args, data=None):
        result = subprocess.run([str(folder/(binary+suffix)), *args], cwd=folder,
                                input=data, capture_output=True, timeout=90)
        require(result.returncode == 0, f"{binary} failed: {result.stderr[:500]!r}")
        return json.loads(result.stdout)

    for create, backend in [("create", "btree"), ("create-legacy", "legacy")]:
        instance = "../test-" + backend
        schema, seed, order, cancel = ["examples/" + name for name in EXAMPLES]
        require(run("flashdb-db", create, instance, schema)["backend"] == backend, backend)
        def atomic(file):
            response = run("flashdb-db", "atomic", instance, file)
            require(response["main"]["status"] == "committed", file)
            return response.get("returned")
        atomic(seed)
        placed = atomic(order)
        require(placed["order"][0]["total"] == 1095 and len(placed["lines"]) == 3, "order")
        cancelled = atomic(cancel)
        require(cancelled["order"] == [] and cancelled["lines"] == [], "cancel")
        expected = [{"sku":"A","stock":10}, {"sku":"B","stock":20}]
        require(cancelled["products"] == expected, "cancel stock")
        find = dict(entity="Product", select=["sku","stock"], order_by=["sku"], limit=10)
        read = dict(op="read", request=dict(version=1, blocks={"q":dict(find=find)}))
        result = run("flashdb-session", instance, data=json.dumps(read).encode()+b"\n")
        require(result["ok"] and result["result"]["blocks"]["q"] == expected, "reopen stock")


    schema, seed, order, query = ["examples/" + name for name in CATALOG]
    instance = "../test-catalog"
    require(run("flashdb-db", "create", instance, schema)["backend"] == "btree", "catalog")
    for request in (seed, order):
        result = run("flashdb-db", "atomic", instance, request)
        require(result["main"]["status"] == "committed", request)
    blocks = run("flashdb-db", "read-page", instance, query)["blocks"]
    require(blocks == {
        "orders": [{"order_no": "O4", "status": "open"}],
        "movements": [{"line_no": 0, "loc": "X", "order_no": "O4", "sku": "A"},
                      {"line_no": 1, "loc": "Y", "order_no": "O4", "sku": "B"}],
        "stock": [{"loc": "X", "on_hand": 8, "sku": "A"},
                  {"loc": "Y", "on_hand": 0, "sku": "B"}],
    }, "dependent catalog read")


def package(output, cargo, offline):
    output = output.resolve()
    output.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=output) as tmp:
        stage = Path(tmp)
        source = stage/"source"
        source.mkdir()
        for name in ("Cargo.toml", "Cargo.lock", "LICENSE.md", "engine/Cargo.toml",
                     "bench/nvme-bench/Cargo.toml", "bench/nvme-bench/src/main.rs",
                     "docs/7_INTERFACE.md", *("examples/"+x for x in EXAMPLES + CATALOG)):
            target = source/name
            target.parent.mkdir(exist_ok=True, parents=True)
            shutil.copyfile(ROOT/name, target)
        shutil.copytree(ROOT/"engine/src", source/"engine/src")
        inputs = inventory(source)
        inputs["scripts/package-native.py"] = sha(Path(__file__))
        version = tomllib.loads((source/"engine/Cargo.toml").read_text())["package"]["version"]
        info = subprocess.check_output([cargo, "-Vv"], cwd=source, text=True)
        host = next(line.split()[1] for line in info.splitlines() if line.startswith("host:"))
        require(host.startswith("x86_64-") and ("-windows-" in host or "-linux-" in host), host)
        suffix = ".exe" if "-windows-" in host else ""
        command = [cargo, "build", "--locked", "--release", "-j", "2", "--target-dir", "../build",
                   "--target", host, "--bin", "flashdb-db", "--bin", "flashdb-session"]
        if offline:
            command.append("--offline")
        subprocess.run(command, cwd=source, check=True)
        require(inputs == {**inventory(source), "scripts/package-native.py": sha(Path(__file__))},
                "source changed during build")
        name = f"flashdb-{version}-{host}"
        folder = stage/name
        shutil.copytree(source/"examples", folder/"examples")
        shutil.copyfile(source/"LICENSE.md", folder/"LICENSE.md")
        for binary in ("flashdb-db", "flashdb-session"):
            shutil.copy2(stage/"build"/host/"release"/(binary+suffix), folder/(binary+suffix))
        text = (source/"docs/7_INTERFACE.md").read_text(encoding="utf-8")
        parts = text.split("\n## Historical design contracts\n")
        require(len(parts)==2 and parts[1].lstrip().startswith("The remaining sections preserve") and
                parts[0].strip() and ".scratch/" not in parts[0], "public interface boundary")
        interface = parts[0].replace("../examples/", "examples/")
        for label in ("catalog join test", "existing-order regression"):
            interface = interface.replace(f"[{label}](../engine/tests/logical_model.rs)",
                                          f"{label} (source: engine/tests/logical_model.rs)")
        (folder/"INTERFACE.md").write_text(interface.rstrip()+"\n", encoding="utf-8")
        cli = "./flashdb-db" + suffix
        commands = [f"{cli} {op} demo examples/{file}" for op, file in
                    zip(("create", "atomic", "atomic", "atomic"), EXAMPLES)]
        (folder/"README.txt").write_text(
            f"Flashdb {version} ({host})\nSingle-writer research prototype. Use a new demo directory.\n"
            "Run from this extracted folder. On Linux use unzip to preserve execute permissions.\n\n"
            + "\n".join(commands) + "\n\nExpect total 1095, then restored stock A=10 B=20.\n"
            f"./flashdb-session{suffix} demo accepts JSONL on stdin. Close stdin to exit.\n"
            "For a dependent catalog read follow INTERFACE.md using the place-order examples.\n"
            "Historical commands such as flashdb-query require a separate build from source.\n"
            "See INTERFACE.md for limits. Back up only a closed instance. No power-loss proof.\n",
            encoding="utf-8")
        manifest = dict(version=version, host=host, cargo=info.splitlines()[0],
                        inputs=inputs, files=inventory(folder))
        (folder/"BUILD.json").write_text(json.dumps(manifest, indent=2)+"\n", encoding="utf-8")
        archive = stage/(name+".zip")
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as out:
            for path in sorted(folder.rglob("*")):
                if path.is_file():
                    out.write(path, path.relative_to(stage).as_posix())
        unpack = stage/"extracted"
        with zipfile.ZipFile(archive) as bundle:
            bundle.extractall(unpack)
            if not suffix:
                for binary in ("flashdb-db", "flashdb-session"):
                    entry = bundle.getinfo(name+"/"+binary)
                    require(entry.external_attr >> 16 & 0o111, "missing execute mode")
                    (unpack/name/binary).chmod(0o755)
        require(inventory(unpack/name) == inventory(folder), "extracted file mismatch")
        smoke(unpack/name, suffix)
        digest = sha(archive)
        destination = output/f"{name}-{digest[:12]}.zip"
        os.replace(archive, destination)
        print(json.dumps(dict(archive=str(destination), sha256=digest, host=host)))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT/"target/native")
    parser.add_argument("--cargo", default="cargo")
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    package(args.output, args.cargo, args.offline)
