"""Run a harness contrast experiment end to end without showing its key (docs/methodology/harness-contrast.md).

An experiment is described by docs/methodology/harness-experiments/<experiment>/experiment.json:

    {"harness": "<frozen harness commit>", "candidate": "<patch path or null>", "cases": ["P1", ...], "runs": 2}

Variant A is the frozen harness; variant B adds the candidate patch, and exists only when there is one. Every case of
docs/methodology/review-bench.tsv listed in "cases" is reviewed "runs" times with each variant.

Usage:
    python -I scripts/harness/run_experiment.py prepare <experiment> [--workdir <folder>]
    python -I scripts/harness/run_experiment.py run <experiment> [--workdir <folder>]
    python -I scripts/harness/run_experiment.py status <experiment> [--workdir <folder>]
    python -I scripts/harness/run_experiment.py package <experiment> [--workdir <folder>]
    python -I scripts/harness/run_experiment.py reveal <experiment> [--workdir <folder>]

- prepare: checks the work folder (default ~/.cache/krummi-harness/<experiment>) and writes a clean CODEX_HOME there.
- run: reviews every slot (case, variant, run) that has no valid run yet, in random order, each from a case built
  just before it, through the codex-review wrapper. A run whose wrapper result is not a review, or whose logs show a
  failed command naming an environment failure, is invalid and is repeated from a new case, up to MAX_ATTEMPTS
  attempts per slot. Prints only attempt IDs, never a case's variant.
- status: counts slots and attempts.
- package: writes the blind reports R<n>.md in the experiment folder and the key in the work folder, unprinted.
- reveal: once adjudication.tsv in the experiment folder adjudicates every report, joins it with the key, writes
  results.md and key.tsv in the experiment folder and prints the results.

Exit 0 on success; 1 when slots are left without a valid run; 2 on a usage or experiment error.
"""

import argparse
import csv
import json
import os
import random
import re
import secrets
import shutil
import subprocess
import sys
import time
import tomllib
from dataclasses import dataclass
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
BENCH = Path("docs/methodology/review-bench.tsv")
WRAPPER = Path(".claude/skills/codex-review/scripts/Invoke-CodexReview.ps1")
WORK_ROOT = Path.home() / ".cache" / "krummi-harness"

# A review's cargo builds fill tens of GB: E1 filled a 16 GB tmpfs. A case is never built on tmpfs or under /tmp.
MIN_FREE = 20 << 30
FORBIDDEN_ROOTS = (Path("/tmp"),)
# An environment failure repeats the run; a slot that keeps failing stops the run instead of looping.
MAX_ATTEMPTS = 3

PLAN = "plan.tsv"
KEY = "key.tsv"
ADJUDICATION = "adjudication.tsv"
RESULTS = "results.md"
PLAN_FIELDS = ("attempt", "case", "variant", "run", "status", "reason", "start", "seconds", "base", "head",
               "wrapper_status", "open_findings", "model", "effort")
KEY_FIELDS = ("report", "case", "variant", "run", "attempt", "start", "seconds", "wrapper_status", "open_findings",
              "model", "effort", "input_tokens", "cached_input_tokens", "output_tokens")
ADJUDICATION_FIELDS = ("report", "expected", "other_valid", "false_positives", "pending", "evidence")

# The outcome of the expected finding, by case kind (design, "Tipos de caso"); a clean case has none.
DETECTION = ("detected", "partial", "missed")
OUTCOMES = {"missed": DETECTION, "detected": DETECTION, "known-fp": ("avoided", "reported"), "clean": ("n/a",)}
OUTCOME_ORDER = DETECTION + ("avoided", "reported", "n/a")

# OS-level messages only: Krummi's own code and tests name DiskFull and ENOSPC, so those words prove nothing.
ENV_FAILURE = re.compile(
    r"No space left on device|os error 28\b|Disk quota exceeded|os error 122\b|Cannot allocate memory|os error 12\b"
    r"|memory allocation of \d+ bytes failed|Too many open files|os error 24\b|SIGKILL|signal: 9\b|^Killed$",
    re.IGNORECASE | re.MULTILINE)
EXIT_CODE = re.compile(r'"exit_code"\s*:\s*(-?\d+)|Process exited with code (-?\d+)|Exit code:\s*(-?\d+)')
LOCAL_PATH = re.compile(r"(?:/tmp|/home/[^/\s]+)(?:/[^\s`'\")\],;]*)?")


class ExperimentError(Exception):
    pass


@dataclass(frozen=True)
class Case:
    id: str
    kind: str
    feature: str
    base: str
    head: str
    paths: str
    forbid: list


@dataclass(frozen=True)
class Experiment:
    name: str
    repo: Path
    folder: Path
    harness: str
    candidate: Path | None
    cases: dict
    runs: int

    @property
    def variants(self) -> tuple:
        return ("A", "B") if self.candidate else ("A",)


def remove(path: Path) -> None:
    if path.is_symlink() or path.is_file():
        path.unlink()
    elif path.exists():
        shutil.rmtree(path)


def read_table(path: Path) -> list:
    with path.open(encoding="utf-8", newline="") as handle:
        return list(csv.DictReader(handle, delimiter="\t"))


def write_table(path: Path, fields, rows) -> None:
    with path.open("w", encoding="utf-8", newline="") as handle:
        writer = csv.DictWriter(handle, fields, delimiter="\t", lineterminator="\n", extrasaction="ignore")
        writer.writeheader()
        writer.writerows(rows)


def load_experiment(repo: Path, folder: Path) -> Experiment:
    try:
        spec = json.loads((folder / "experiment.json").read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ExperimentError(f"Cannot read {folder / 'experiment.json'}: {error}") from error
    if not isinstance(spec.get("harness"), str) or not spec["harness"]:
        raise ExperimentError("experiment.json needs the frozen harness commit in 'harness'.")
    runs = spec.get("runs", 1)
    if not isinstance(runs, int) or isinstance(runs, bool) or runs < 1:
        raise ExperimentError("experiment.json needs 'runs' to be a whole number of at least 1.")
    candidate = None
    if spec.get("candidate"):
        candidate = (repo / spec["candidate"]).resolve()
        if not candidate.is_file():
            raise ExperimentError(f"The candidate patch does not exist: {spec['candidate']}")
    wanted = spec.get("cases")
    if not isinstance(wanted, list) or not wanted:
        raise ExperimentError("experiment.json needs a non-empty list of bench case IDs in 'cases'.")
    bench = {row["case_id"]: row for row in read_table(repo / BENCH)}
    unknown = [c for c in wanted if c not in bench]
    if unknown:
        raise ExperimentError(f"Unknown bench cases: {', '.join(map(str, unknown))}")
    cases = {}
    for cid in wanted:
        row = bench[cid]
        if row["kind"] not in OUTCOMES:
            raise ExperimentError(f"Case {cid} has an unknown kind: {row['kind']}")
        cases[cid] = Case(cid, row["kind"], row["feature"], row["base"], row["head"], row["paths"],
                          [t.strip() for t in row["forbid"].split(" ; ") if t.strip()])
    return Experiment(folder.name, repo, folder, spec["harness"], candidate, cases, runs)


def slots(experiment: Experiment) -> list:
    return [(cid, variant, str(run)) for cid in experiment.cases for variant in experiment.variants
            for run in range(1, experiment.runs + 1)]


def mount_type(path: Path, mounts: str) -> str:
    """The file system type of the longest mount point that contains path, from /proc/mounts text."""
    best, kind = -1, ""
    for line in mounts.splitlines():
        fields = line.split()
        if len(fields) < 3:
            continue
        point = Path(fields[1])
        if (path == point or point in path.parents) and len(point.parts) > best:
            best, kind = len(point.parts), fields[2]
    return kind


def proc_mounts() -> str:
    try:
        return Path("/proc/mounts").read_text(encoding="utf-8")
    except OSError:
        return ""


def check_workdir(path: Path, min_free: int, mounts=None, forbidden=FORBIDDEN_ROOTS) -> None:
    """Refuses a work folder under /tmp, on tmpfs, or with less than min_free bytes free."""
    path = path.resolve()
    for root in forbidden:
        if path == root or root in path.parents:
            raise ExperimentError(f"The work folder is under {root}, which is not for cases: {path}")
    if mount_type(path, proc_mounts() if mounts is None else mounts) == "tmpfs":
        raise ExperimentError(f"The work folder is on tmpfs, in memory: {path}")
    existing = next(p for p in (path, *path.parents) if p.exists())
    free = shutil.disk_usage(existing).free
    if free < min_free:
        raise ExperimentError(f"The work folder has {free / (1 << 30):.1f} GiB free; it needs "
                              f"{min_free / (1 << 30):.0f} GiB free: {path}")


def toml_value(value) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (int, float)):
        return str(value)
    return json.dumps(str(value))


def prepare(experiment: Experiment, work: Path, codex_source: Path) -> None:
    """Writes the clean CODEX_HOME: the user's AGENTS.md, skills and [agents] settings, no plugins, MCP or memories."""
    check_workdir(work, MIN_FREE)
    home = work / "codex-home"
    if home.exists():
        raise ExperimentError(f"The experiment is already prepared: {home}")
    home.mkdir(parents=True)
    for name in ("AGENTS.md",):
        if (codex_source / name).is_file():
            shutil.copy2(codex_source / name, home / name)
    if (codex_source / "skills").is_dir():
        shutil.copytree(codex_source / "skills", home / "skills", symlinks=True)
    (home / "auth.json").symlink_to((codex_source / "auth.json").resolve())
    agents = {}
    if (codex_source / "config.toml").is_file():
        agents = tomllib.loads((codex_source / "config.toml").read_text(encoding="utf-8")).get("agents", {})
    lines = ["[agents]"] + [f"{k} = {toml_value(v)}" for k, v in agents.items() if not isinstance(v, (dict, list))]
    (home / "config.toml").write_text("\n".join(lines) + "\n", encoding="utf-8")
    write_table(work / PLAN, PLAN_FIELDS, [])
    print(f"Prepared {len(slots(experiment))} slots in {work}")


def build_case(experiment: Experiment, case: Case, variant: str, out: Path) -> dict:
    command = [sys.executable, "-I", str(REPO / "scripts/harness/build_case.py"), "--repo", str(experiment.repo),
               "--base", case.base, "--head", case.head, "--harness", experiment.harness, "--out", str(out)]
    if variant == "B":
        command += ["--candidate", str(experiment.candidate)]
    if case.paths:
        command += ["--paths", case.paths]
    for term in case.forbid:
        command += ["--forbid", term]
    done = subprocess.run(command, capture_output=True, text=True, encoding="utf-8")
    if done.returncode != 0:
        raise ExperimentError(f"Building a case of {case.id} failed (exit {done.returncode}): {done.stderr.strip()}")
    return json.loads(done.stdout)


def review_case(experiment: Experiment, case: Case, case_dir: Path, codex_home: Path, logs: Path) -> dict:
    built = read_build(case_dir)
    command = ["pwsh", "-NoProfile", "-File", str(experiment.repo / WRAPPER), "-Repo", str(case_dir),
               "-Range", f"{built['base']}..{built['head']}", "-Feature", case.feature]
    if case.paths:
        command += ["-Paths", case.paths]
    done = subprocess.run(command, capture_output=True, text=True, encoding="utf-8",
                          env={**os.environ, "CODEX_HOME": str(codex_home)})
    (logs / "wrapper.err").write_text(done.stderr, encoding="utf-8")
    try:
        result = json.loads(done.stdout)
    except ValueError:
        return {"status": "error", "message": f"no JSON result (exit {done.returncode})"}
    if result.get("logDir") and Path(result["logDir"]).is_dir():
        shutil.copytree(result["logDir"], logs, dirs_exist_ok=True)
    return result


def read_build(case_dir: Path) -> dict:
    return json.loads((case_dir.parent / f"{case_dir.name}.build.json").read_text(encoding="utf-8"))


def failed_outputs(record):
    """The outputs of failed commands in one log record: a coordinator event or a reviewer session item."""
    item = record.get("item") or {}
    if item.get("type") == "command_execution":
        if item.get("exit_code") not in (0, None):
            yield str(item.get("aggregated_output", ""))
        return
    payload = record.get("payload") or {}
    if payload.get("type") in ("function_call_output", "custom_tool_call_output"):
        text = str(payload.get("output", ""))
        codes = [int(next(g for g in m.groups() if g is not None)) for m in EXIT_CODE.finditer(text)]
        if any(code != 0 for code in codes):
            yield text


def environment_failure(paths) -> str | None:
    """The first environment failure a failed command reports in these JSON-lines logs, or None."""
    for path in paths:
        for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
            try:
                record = json.loads(line)
            except ValueError:
                continue
            if not isinstance(record, dict):
                continue
            for output in failed_outputs(record):
                found = ENV_FAILURE.search(output)
                if found:
                    start = output.rfind("\n", 0, found.start()) + 1
                    end = output.find("\n", found.end())
                    return output[start:end if end >= 0 else None].strip()[:200]
    return None


def trust(codex_home: Path, case_dir: Path) -> None:
    with (codex_home / "config.toml").open("a", encoding="utf-8") as handle:
        handle.write(f'\n[projects.{json.dumps(str(case_dir))}]\ntrust_level = "trusted"\n')


def new_attempt(plan: list) -> str:
    used = {row["attempt"] for row in plan}
    while (attempt := secrets.token_hex(3)) in used:
        pass
    return attempt


def run(experiment: Experiment, work: Path, build=build_case, review=review_case) -> int:
    home, plan_path = work / "codex-home", work / PLAN
    if not plan_path.is_file():
        raise ExperimentError(f"The experiment is not prepared: run prepare first ({work})")
    plan = read_table(plan_path)
    done = {(r["case"], r["variant"], r["run"]) for r in plan if r["status"] == "valid"}
    pending = [s for s in slots(experiment) if s not in done]
    random.SystemRandom().shuffle(pending)
    ran, left = 0, 0
    for cid, variant, run_no in pending:
        valid = False
        while not valid and sum((r["case"], r["variant"], r["run"]) == (cid, variant, run_no) for r in plan) \
                < MAX_ATTEMPTS:
            check_workdir(work, MIN_FREE)
            attempt = new_attempt(plan)
            case_dir, logs = work / "cases" / attempt, work / "logs" / attempt
            case_dir.mkdir(parents=True)
            logs.mkdir(parents=True)
            case = experiment.cases[cid]
            built = build(experiment, case, variant, case_dir)
            (case_dir.parent / f"{attempt}.build.json").write_text(json.dumps(built), encoding="utf-8")
            trust(home, case_dir)
            started, clock = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), time.time()
            result = review(experiment, case, case_dir, home, logs)
            seconds = round(time.time() - clock)
            sessions = [p for p in (home / "sessions").rglob("*.jsonl") if p.stat().st_mtime >= clock - 1] \
                if (home / "sessions").is_dir() else []
            if result.get("status") not in ("approved", "findings"):
                reason = f"wrapper {result.get('status', 'error')}: {result.get('message', '')}".strip()
            elif failure := environment_failure([*logs.glob("*.jsonl"), *sessions]):
                reason = f"environment failure: {failure}"
            else:
                reason = ""
            # The compiled target/ is tens of GB and no part of the review; the report stays for packaging.
            remove(case_dir / "target")
            reviewer = ((result.get("telemetry") or {}).get("reviewers") or [{}])[0]
            valid = not reason
            plan.append({"attempt": attempt, "case": cid, "variant": variant, "run": run_no,
                         "status": "valid" if valid else "invalid", "reason": reason, "start": started,
                         "seconds": seconds, "base": built["base"], "head": built["head"],
                         "wrapper_status": result.get("status", ""),
                         "open_findings": len(result.get("openFindings") or []),
                         "model": reviewer.get("model", ""), "effort": reviewer.get("effort", "")})
            write_table(plan_path, PLAN_FIELDS, plan)
            ran += 1
            print(f"attempt {attempt}: {'valid' if valid else 'invalid: ' + reason} ({seconds} s)")
        left += not valid
    print(f"ran {ran} attempts; {left} slots left")
    return 1 if left else 0


def status(experiment: Experiment, work: Path) -> None:
    plan = read_table(work / PLAN) if (work / PLAN).is_file() else []
    valid = {(r["case"], r["variant"], r["run"]) for r in plan if r["status"] == "valid"}
    print(f"{len(valid)} of {len(slots(experiment))} slots have a valid run; "
          f"{sum(r['status'] != 'valid' for r in plan)} invalid attempts")


def tokens(logs: Path) -> dict:
    usage = {}
    events = logs / "events.jsonl"
    if events.is_file():
        for line in events.read_text(encoding="utf-8", errors="replace").splitlines():
            if '"turn.completed"' in line:
                usage = json.loads(line).get("usage", {})
    return usage


def blind(text: str, row: dict, case_dir: Path) -> str:
    """Removes what ties a report to its run: the case's commits, its folder, its attempt ID and local paths."""
    for commit, label in ((row["base"], "<base>"), (row["head"], "<head>")):
        text = re.sub(rf"\b{re.escape(commit[:7])}[0-9a-f]*\b", label, text)
    text = text.replace(str(case_dir), "<case>").replace(row["attempt"], "<case>")
    return LOCAL_PATH.sub("<path>", text)


def package(experiment: Experiment, work: Path) -> None:
    if (work / KEY).exists() or any(experiment.folder.glob("R*.md")):
        raise ExperimentError(f"The reports are already packaged in {experiment.folder}")
    plan = read_table(work / PLAN)
    chosen = {}
    for row in plan:
        if row["status"] == "valid":
            chosen.setdefault((row["case"], row["variant"], row["run"]), row)
    missing = [s for s in slots(experiment) if s not in chosen]
    if missing:
        raise ExperimentError(f"{len(missing)} slots have no valid run: run the experiment first")
    rng, key, number = random.SystemRandom(), [], 1
    blinded = []
    for cid in experiment.cases:
        group = [row for slot, row in chosen.items() if slot[0] == cid]
        rng.shuffle(group)
        for row in group:
            case_dir = work / "cases" / row["attempt"]
            found = sorted(case_dir.glob("docs/reviews/*/*-code.md"))
            if len(found) != 1:
                raise ExperimentError(f"Attempt {row['attempt']} has {len(found)} review reports, not one")
            name = f"R{number}"
            text = blind(found[0].read_text(encoding="utf-8"), row, case_dir)
            blinded.append((name, f"<!-- Blind report {name} of case {cid}; the variant is withheld until "
                                  f"adjudication. -->\n\n{text}"))
            key.append({**row, "report": name, **tokens(work / "logs" / row["attempt"])})
            number += 1
    for name, text in blinded:
        (experiment.folder / f"{name}.md").write_text(text, encoding="utf-8")
    write_table(work / KEY, KEY_FIELDS, key)
    print(f"Packaged {len(blinded)} blind reports in {experiment.folder}")


def read_adjudication(experiment: Experiment, key: list) -> dict:
    path = experiment.folder / ADJUDICATION
    if not path.is_file():
        raise ExperimentError(f"There is no adjudication yet: {path}")
    kinds = {k["report"]: experiment.cases[k["case"]].kind for k in key}
    rows = {}
    for row in read_table(path):
        report = row.get("report", "")
        if report not in kinds or report in rows:
            raise ExperimentError(f"Adjudication row for an unknown or repeated report: {report!r}")
        if row.get("expected") not in OUTCOMES[kinds[report]]:
            raise ExperimentError(f"{report}: expected must be one of {', '.join(OUTCOMES[kinds[report]])}, "
                                  f"not {row.get('expected')!r}")
        for field in ("other_valid", "false_positives", "pending"):
            if not (row.get(field) or "").isdigit():
                raise ExperimentError(f"{report}: {field} must be a whole number of at least 0")
        if not (row.get("evidence") or "").strip():
            raise ExperimentError(f"{report}: evidence is empty")
        rows[report] = row
    missing = [r for r in kinds if r not in rows]
    if missing:
        raise ExperimentError(f"Reports not adjudicated yet: {', '.join(missing)}")
    return rows


def reveal(experiment: Experiment, work: Path) -> None:
    key = read_table(work / KEY)
    adjudication = read_adjudication(experiment, key)
    lines = ["| Case | Variant | Runs | Expected finding | Other valid | False positives | Pending | Mean time | "
             "Input tokens (cached) | Output tokens |", "|---|---|---|---|---|---|---|---|---|---|"]
    for cid in experiment.cases:
        for variant in experiment.variants:
            group = [k for k in key if k["case"] == cid and k["variant"] == variant]
            adj = [adjudication[k["report"]] for k in group]
            outcomes = ", ".join(f"{o} {n}" for o in OUTCOME_ORDER if (n := sum(a["expected"] == o for a in adj)))
            total = {f: sum(int(a[f]) for a in adj) for f in ("other_valid", "false_positives", "pending")}
            used = {f: sum(int(k.get(f) or 0) for k in group)
                    for f in ("input_tokens", "cached_input_tokens", "output_tokens")}
            minutes = sum(int(k["seconds"]) for k in group) / len(group) / 60
            lines.append(f"| {cid} | {variant} | {len(group)} | {outcomes} | {total['other_valid']} | "
                         f"{total['false_positives']} | {total['pending']} | {minutes:.1f} min | "
                         f"{used['input_tokens']} ({used['cached_input_tokens']}) | {used['output_tokens']} |")
    table = "\n".join(lines) + "\n"
    write_table(experiment.folder / KEY, KEY_FIELDS, key)
    (experiment.folder / RESULTS).write_text(f"# {experiment.name}: results\n\n{table}", encoding="utf-8")
    print(table, end="")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("command", choices=("prepare", "run", "status", "package", "reveal"))
    parser.add_argument("experiment")
    parser.add_argument("--workdir", type=Path)
    args = parser.parse_args()
    try:
        experiment = load_experiment(REPO, REPO / "docs/methodology/harness-experiments" / args.experiment)
        work = (args.workdir or WORK_ROOT / args.experiment).resolve()
        if args.command == "prepare":
            prepare(experiment, work, Path(os.environ.get("CODEX_HOME", Path.home() / ".codex")))
        elif args.command == "run":
            return run(experiment, work)
        elif args.command == "status":
            status(experiment, work)
        elif args.command == "package":
            package(experiment, work)
        else:
            reveal(experiment, work)
    except ExperimentError as error:
        print(error, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
