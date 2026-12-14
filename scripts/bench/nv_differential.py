"""The differential check of AC-NV3 (vector kernels PRD): the base commit and the library with each instruction cap
give the same rows, order and distance bits on a store written by the base.

usage: python -I scripts/bench/nv_differential.py --base <commit> --work <folder> [--caps sse2,avx2,avx512]

It exports the base commit with `git archive`, builds `nv_differential/` once against it and once against the working
tree with each cap feature, writes the store with the base build, gives each build its own copy, and compares their
outputs byte for byte. Exit status 0 when every output is the base's and the base's has no error line, 1
otherwise.
"""

import argparse
import hashlib
import io
import shutil
import subprocess
import sys
import tarfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TOOL = Path(__file__).resolve().parent / "nv_differential"


def run(args, **kwargs):
    print("+", " ".join(str(a) for a in args), flush=True)
    subprocess.run(args, check=True, **kwargs)


def export(commit, dest):
    data = subprocess.run(
        ["git", "-C", str(ROOT), "archive", "--format=tar", commit], check=True, capture_output=True
    ).stdout
    with tarfile.open(fileobj=io.BytesIO(data)) as tar:
        tar.extractall(dest, filter="data")


def build(work, side, source, feature):
    crate = work / f"tool-{side}"
    shutil.rmtree(crate, ignore_errors=True)
    (crate / "src").mkdir(parents=True)
    shutil.copy(TOOL / "src" / "main.rs", crate / "src" / "main.rs")
    shutil.copy(source / "Cargo.lock", crate / "Cargo.lock")
    features = f', features = ["{feature}"]' if feature else ""
    manifest = (TOOL / "Cargo.toml.in").read_text(encoding="utf-8")
    manifest = manifest.replace("@SOURCE@", source.as_posix()).replace("@FEATURES@", features)
    (crate / "Cargo.toml").write_text(manifest, encoding="utf-8", newline="\n")
    target = work / "target"
    run(["cargo", "build", "--release", "--manifest-path", str(crate / "Cargo.toml"), "--target-dir", str(target)])
    name = "nv_differential.exe" if sys.platform == "win32" else "nv_differential"
    binary = work / f"bin-{side}-{name}"
    shutil.copy(target / "release" / name, binary)
    return binary


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--base", required=True)
    parser.add_argument("--work", required=True, type=Path)
    parser.add_argument("--caps", default="sse2,avx2,avx512")
    args = parser.parse_args()
    work = args.work.resolve()
    work.mkdir(parents=True, exist_ok=True)
    base_source = work / "base-src"
    shutil.rmtree(base_source, ignore_errors=True)
    export(args.base, base_source)

    sides = [("base", base_source, None)]
    sides += [(f"cap-{cap}", ROOT, f"distance-cap-{cap}") for cap in args.caps.split(",") if cap]
    binaries = {side: build(work, side, source, feature) for side, source, feature in sides}

    store = work / "store"
    shutil.rmtree(store, ignore_errors=True)
    run([str(binaries["base"]), "write", str(store)])

    outputs = {}
    for side, _, _ in sides:
        copy = work / f"copy-{side}"
        shutil.rmtree(copy, ignore_errors=True)
        shutil.copytree(store, copy)
        output = work / f"out-{side}.txt"
        run([str(binaries[side]), "read", str(copy), str(output)])
        outputs[side] = output

    reference = outputs["base"].read_text(encoding="utf-8").splitlines()
    print(f"\nbase: {len(reference)} lines, sha256 {digest(outputs['base'])}")
    same = True
    for side, output in outputs.items():
        if side == "base":
            continue
        lines = output.read_text(encoding="utf-8").splitlines()
        equal = output.read_bytes() == outputs["base"].read_bytes()
        print(f"{side}: {len(lines)} lines, sha256 {digest(output)}, {'identical' if equal else 'DIFFERENT'}")
        if not equal:
            same = False
            for n, (a, b) in enumerate(zip(reference, lines)):
                if a != b:
                    print(f"  first difference at line {n + 1}:\n  base: {a[:300]}\n  {side}: {b[:300]}")
                    break
    # Outputs that agree only because every side failed the same way compared no distance: an error line fails too.
    errors = sum(" error " in line for line in reference)
    print(f"lines with an error in the base output: {errors}")
    sys.exit(0 if same and errors == 0 else 1)


main()
