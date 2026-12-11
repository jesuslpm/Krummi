"""Build the isolated repository a harness experiment reviews (docs/methodology/harness-contrast.md).

The repository has two commits, the base and the head of a historical range, and nothing else from the source
repository's history. Both commits drop the review evidence (reports, catalog, archived runs, Engram exports) and
carry the same reviewer harness, taken from one frozen commit and optionally changed by a candidate patch, so the
diff between them is only the historical product change.

Usage:
    python -I scripts/harness/build_case.py --base <rev> --head <rev> --harness <rev> --out <new folder>
        [--repo <path>] [--candidate <patch>] [--paths <pathspec>[,<pathspec>...]] [--forbid <regex>]...

Prints a JSON summary. Exit 0 when the case is built and checked, 1 when the diff differs from the historical one
or a --forbid term is readable in either commit, 2 on a usage error such as an output folder that is not empty.
"""

import argparse
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
from pathlib import Path

# Review evidence a reviewer must never read: earlier reviews and their resolutions, closing reports, archived
# runs, the findings catalog, exported memories, and this experiment's own records.
EXCLUDED = (
    "docs/reviews",
    "docs/reports",
    "odd/done",
    ".engram",
    "docs/methodology/review-findings.tsv",
    "docs/methodology/review-bench.tsv",
    "docs/methodology/harness-experiments.md",
    "docs/methodology/harness-contrast.md",
    "docs/methodology/harness-candidates",
    "scripts/harness",
)

# The reviewer harness under test, identical in both commits.
HARNESS = (
    "AGENTS.md",
    "CLAUDE.md",
    ".agents",
    ".codex",
    "docs/methodology/review-rules.md",
)

IDENTITY = {
    "GIT_AUTHOR_NAME": "harness-case",
    "GIT_AUTHOR_EMAIL": "harness-case@localhost",
    "GIT_COMMITTER_NAME": "harness-case",
    "GIT_COMMITTER_EMAIL": "harness-case@localhost",
    "GIT_AUTHOR_DATE": "2000-01-01T00:00:00Z",
    "GIT_COMMITTER_DATE": "2000-01-01T00:00:00Z",
}


def git(repo: Path, *args: str, ok=(0,), raw=False):
    run = subprocess.run(["git", "-C", str(repo), *args], capture_output=True,
                         env={**os.environ, **IDENTITY})
    if run.returncode not in ok:
        sys.exit(f"git {' '.join(args)} failed: {run.stderr.decode(errors='replace').strip()}")
    return run if raw else run.stdout.decode()


def remove(path: Path) -> None:
    if path.is_dir() and not path.is_symlink():
        shutil.rmtree(path)
    elif path.exists() or path.is_symlink():
        path.unlink()


def extract(repo: Path, rev: str, out: Path, *paths: str) -> None:
    data = git(repo, "archive", "--format=tar", rev, *(["--", *paths] if paths else []), raw=True).stdout
    with tarfile.open(fileobj=io.BytesIO(data)) as tar:
        tar.extractall(out, filter="data")


def snapshot(repo: Path, rev: str, harness: str, candidate, out: Path, message: str) -> str:
    for entry in out.iterdir():
        if entry.name != ".git":
            remove(entry)
    extract(repo, rev, out)
    for rel in EXCLUDED + HARNESS:
        remove(out / rel)
    present = [rel for rel in HARNESS if git(repo, "ls-tree", "--name-only", harness, "--", rel).strip()]
    extract(repo, harness, out, *present)
    if candidate:
        git(out, "apply", str(candidate))
    git(out, "add", "-A")
    git(out, "commit", "-q", "--allow-empty", "-m", message)
    return git(out, "rev-parse", "HEAD").strip()


def pathspec(paths) -> list:
    return [*(paths or ["."]), *(f":(exclude){rel}" for rel in EXCLUDED + HARNESS)]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--repo", type=Path, default=Path("."))
    parser.add_argument("--base", required=True)
    parser.add_argument("--head", required=True)
    parser.add_argument("--harness", required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--candidate", type=Path)
    parser.add_argument("--paths", type=lambda text: [p for p in text.split(",") if p])
    parser.add_argument("--forbid", action="append", default=[])
    args = parser.parse_args()

    repo, out = args.repo.resolve(), args.out.resolve()
    if out.exists() and any(out.iterdir()):
        print(f"The output folder is not empty: {out}", file=sys.stderr)
        return 2
    candidate = args.candidate.resolve() if args.candidate else None
    base, head, harness = (git(repo, "rev-parse", "--verify", f"{rev}^{{commit}}").strip()
                           for rev in (args.base, args.head, args.harness))

    out.mkdir(parents=True, exist_ok=True)
    git(out, "init", "-q", "-b", "main")
    message = git(repo, "log", "--reverse", "--format=%B", f"{base}..{head}").strip()
    case_base = snapshot(repo, base, harness, candidate, out, "base")
    case_head = snapshot(repo, head, harness, candidate, out, message or "head")

    spec = pathspec(args.paths)
    historical = git(repo, "diff", "--no-ext-diff", "--binary", "--full-index", base, head, "--", *spec)
    rebuilt = git(out, "diff", "--no-ext-diff", "--binary", "--full-index", case_base, case_head, "--", *spec)
    diff_matches = historical == rebuilt

    leaks = []
    for term in args.forbid:
        hits = git(out, "grep", "-n", "-i", "-E", term, case_base, case_head, ok=(0, 1))
        leaks += hits.splitlines()

    print(json.dumps({
        "source_base": base, "source_head": head, "harness": harness,
        "candidate": str(candidate) if candidate else None, "paths": args.paths,
        "base": case_base, "head": case_head, "diff_matches": diff_matches,
        "changed": git(out, "diff", "--name-only", case_base, case_head).split(),
        "forbidden_hits": len(leaks),
    }, indent=2))
    if not diff_matches:
        print("The rebuilt diff differs from the historical one.", file=sys.stderr)
    for line in leaks:
        print(f"Forbidden term readable: {line}", file=sys.stderr)
    return 0 if diff_matches and not leaks else 1


if __name__ == "__main__":
    sys.exit(main())
