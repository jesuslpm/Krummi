"""Run a harness contrast experiment end to end without showing its key (docs/methodology/harness-contrast.md).

An experiment is described by docs/methodology/harness-experiments/<experiment>/experiment.json:

    {"harness": "<frozen harness commit, full hash>", "candidate": "<patch path or null>", "cases": ["P1", ...],
     "runs": 2}

Variant A is the frozen harness; variant B adds the candidate patch, and exists only when there is one. Every case of
docs/methodology/review-bench.tsv listed in "cases" is reviewed "runs" times with each variant.

Usage:
    python -I scripts/harness/run_experiment.py prepare <experiment> [--workdir <folder>]
    python -I scripts/harness/run_experiment.py run <experiment> [--workdir <folder>]
    python -I scripts/harness/run_experiment.py status <experiment> [--workdir <folder>]
    python -I scripts/harness/run_experiment.py package <experiment> [--workdir <folder>]
    python -I scripts/harness/run_experiment.py reveal <experiment> [--workdir <folder>]
    python -I scripts/harness/run_experiment.py discard <experiment> <report>... [--workdir <folder>]

- prepare: checks the work folder (default ~/.cache/krummi-harness/<experiment>), writes a clean CODEX_HOME there and
  records the inputs every run must share (harness, candidate bytes, cases). run, package, discard and reveal refuse
  to go on when they changed; only the number of runs may grow.
- run: reviews every slot (case, variant, run) that has no valid run yet, in random order, each from a case built
  just before it, through the codex-review wrapper. A run whose wrapper result is not a review, or whose logs show a
  failed command naming an environment failure (a disk-full message only if the disk got nearly full), is invalid
  and is repeated from a new case, up to MAX_ATTEMPTS attempts per slot in one invocation. Each attempt's compiled
  target/ is removed when it ends; an interrupted attempt, and any attempt folder without a plan row, is removed
  whole, and a wrapper that hangs is stopped with its whole process group. Prints only attempt IDs, never a case's
  variant.
- status: counts slots and attempts.
- package: writes the blind reports R<n>.md in the experiment folder and the key in the work folder, unprinted.
- reveal: once adjudication.tsv in the experiment folder adjudicates every report, joins it with the key, writes
  results.md and key.tsv in the experiment folder and prints the results.
- discard: for blind reports the adjudicator found betraying their run (an environment failure only one run suffered),
  marks their runs invalid through the key, without printing it, and removes the packaged reports, the key and the
  adjudication, so run, package and the adjudication are done again.

Exit 0 on success; 1 when slots are left without a valid run; 2 on a usage or experiment error.
"""

import argparse
import contextlib
import csv
import hashlib
import json
import os
import random
import re
import secrets
import shutil
import signal
import subprocess
import sys
import threading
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
# An environment failure repeats the run; a slot that keeps failing stops this invocation instead of looping. A later
# invocation, once the cause is fixed, gets MAX_ATTEMPTS new attempts.
MAX_ATTEMPTS = 3
# A disk-full message only counts if the work folder was nearly full at some point of the review: a reviewer
# reproducing a disk-full defect of the product prints the same message on a disk with room. Free space is sampled
# during the review, because a failed build deletes its partial outputs and frees the disk again.
DISK_LOW = 2 << 30
# A fill-and-free cycle shorter than one interval between samples is missed: an accepted limit, since a failing cargo
# build keeps the disk full for longer than that. A sample that fails counts as a full disk.
DISK_SAMPLE_SECONDS = 2
# How long to wait for the stopped wrapper's pipes and exit: a descendant that left its group can keep them open.
DRAIN_SECONDS = 30
# How long the end of a review waits for the free-space sampler, whose stat call can stall on a hung file system. A
# sampler that does not answer leaves the sampling incomplete, which counts as a full disk.
WATCH_JOIN_SECONDS = 30
# The wrapper stops Codex after 90 minutes (-TimeoutMinutes); this only catches a wrapper that hangs itself.
WRAPPER_TIMEOUT = 100 * 60
PWSH = "pwsh"

PLAN = "plan.tsv"
INPUTS = "inputs.json"
KEY = "key.tsv"
ADJUDICATION = "adjudication.tsv"
ADJUDICATION_NOTES = "adjudication.md"
RESULTS = "results.md"
PLAN_FIELDS = ("attempt", "case", "variant", "run", "status", "reason", "start", "seconds", "base", "head",
               "wrapper_status", "open_findings", "model", "effort")
KEY_FIELDS = ("report", "case", "variant", "run", "attempt", "start", "seconds", "wrapper_status", "open_findings",
              "model", "effort", "input_tokens", "cached_input_tokens", "output_tokens")
ADJUDICATION_FIELDS = ("report", "expected", "other_valid", "false_positives", "pending", "evidence")
DISCARDED = "discarded after packaging: its report betrays its run"

# The outcome of the expected finding, by case kind (design, "Tipos de caso"); a clean case has none.
DETECTION = ("detected", "partial", "missed")
OUTCOMES = {"missed": DETECTION, "detected": DETECTION, "known-fp": ("avoided", "reported"), "clean": ("n/a",)}
OUTCOME_ORDER = DETECTION + ("avoided", "reported", "n/a")

# OS-level messages only: Krummi's own code and tests name DiskFull and ENOSPC, so those words prove nothing.
ENV_FAILURE = re.compile(
    r"No space left on device|os error 28\b|Disk quota exceeded|os error 122\b|Cannot allocate memory|os error 12\b"
    r"|memory allocation of \d+ bytes failed|Too many open files|os error 24\b|SIGKILL|signal: 9\b|^Killed$",
    re.IGNORECASE | re.MULTILINE)
DISK_FAILURE = re.compile(r"No space left on device|os error 28\b|Disk quota exceeded|os error 122\b", re.IGNORECASE)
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

    def inputs(self) -> dict:
        """What every run of the experiment must share: the harness, the candidate's bytes and the cases. The number of
        runs is left out, so more runs can be added."""
        candidate = hashlib.sha256(self.candidate.read_bytes()).hexdigest() if self.candidate else None
        cases = {c.id: [c.kind, c.feature, c.base, c.head, c.paths, c.forbid] for c in self.cases.values()}
        return {"harness": self.harness, "candidate_sha256": candidate, "cases": cases}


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
    if not re.fullmatch(r"[0-9a-f]{40}", spec["harness"]):
        raise ExperimentError("'harness' must be a full commit hash, so the experiment stays frozen: "
                              f"{spec['harness']}")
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
    """Writes the clean CODEX_HOME: the user's AGENTS.md, skills and [agents] settings, no plugins, MCP or memories.

    Nothing is left behind when it fails, so prepare can simply run again."""
    check_workdir(work, MIN_FREE)
    home = work / "codex-home"
    if home.exists():
        raise ExperimentError(f"The experiment is already prepared: {home}")
    if not (codex_source / "auth.json").is_file():
        raise ExperimentError(f"There is no Codex login to link: {codex_source / 'auth.json'}")
    agents = {}
    if (codex_source / "config.toml").is_file():
        try:
            agents = tomllib.loads((codex_source / "config.toml").read_text(encoding="utf-8")).get("agents", {})
        except tomllib.TOMLDecodeError as error:
            raise ExperimentError(f"Cannot read {codex_source / 'config.toml'}: {error}") from error
    home.mkdir(parents=True)
    try:
        if (codex_source / "AGENTS.md").is_file():
            shutil.copy2(codex_source / "AGENTS.md", home / "AGENTS.md")
        if (codex_source / "skills").is_dir():
            shutil.copytree(codex_source / "skills", home / "skills", symlinks=True)
        (home / "auth.json").symlink_to((codex_source / "auth.json").resolve())
        lines = ["[agents]"] + [f"{k} = {toml_value(v)}" for k, v in agents.items()
                                if not isinstance(v, (dict, list))]
        (home / "config.toml").write_text("\n".join(lines) + "\n", encoding="utf-8")
        write_table(work / PLAN, PLAN_FIELDS, [])
        (work / INPUTS).write_text(json.dumps(experiment.inputs(), indent=2), encoding="utf-8")
    except BaseException:
        remove(home)
        remove(work / PLAN)
        raise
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
    command = [PWSH, "-NoProfile", "-File", str(experiment.repo / WRAPPER), "-Repo", str(case_dir),
               "-Range", f"{built['base']}..{built['head']}", "-Feature", case.feature]
    if case.paths:
        command += ["-Paths", case.paths]
    try:
        # Its own process group, so stopping it also stops the Codex and cargo processes it started.
        process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                                   encoding="utf-8", env={**os.environ, "CODEX_HOME": str(codex_home)},
                                   start_new_session=os.name == "posix")
    except OSError as error:
        return {"status": "error", "message": f"cannot run the wrapper: {error}"}
    try:
        stdout, stderr = process.communicate(timeout=WRAPPER_TIMEOUT)
    except subprocess.TimeoutExpired:
        kill_tree(process)
        try:
            stderr = process.communicate(timeout=DRAIN_SECONDS)[1] or ""
        except subprocess.TimeoutExpired:
            stderr = ""
        (logs / "wrapper.err").write_text(stderr, encoding="utf-8")
        return {"status": "error", "message": f"the wrapper did not finish in {WRAPPER_TIMEOUT // 60} min"}
    except BaseException:
        kill_tree(process)
        raise
    (logs / "wrapper.err").write_text(stderr, encoding="utf-8")
    try:
        result = json.loads(stdout)
    except ValueError:
        return {"status": "error", "message": f"no JSON result (exit {process.returncode})"}
    if result.get("logDir") and Path(result["logDir"]).is_dir():
        shutil.copytree(result["logDir"], logs, dirs_exist_ok=True)
    return result


def kill_tree(process) -> None:
    """Stops the wrapper and every process of its group, so nothing of this attempt runs into the next one."""
    if os.name == "posix":
        with contextlib.suppress(ProcessLookupError):
            os.killpg(process.pid, signal.SIGKILL)
    else:
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(process.pid)], capture_output=True)
    with contextlib.suppress(subprocess.TimeoutExpired):
        process.wait(timeout=DRAIN_SECONDS)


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


def environment_failures(paths) -> list:
    """The environment failures failed commands report in these JSON-lines logs, one line each."""
    found_lines = []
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
                    found_lines.append(output[start:end if end >= 0 else None].strip()[:200])
    return found_lines


def disk_free(path: Path) -> int:
    return shutil.disk_usage(path).free


class FreeSpaceWatch:
    """Samples the work folder's free space while a review runs and keeps the lowest sample.

    The sampler thread also takes the last sample, so the end of a review never waits on a stat call longer than
    WATCH_JOIN_SECONDS; when it would, complete is False and lowest is 0."""

    def __init__(self, path: Path):
        self.path, self.stop, self.complete = path, threading.Event(), True

    def free(self) -> int:
        try:
            return disk_free(self.path)
        except OSError:
            return 0

    def __enter__(self):
        self.lowest = self.free()
        self.thread = threading.Thread(target=self.sample, daemon=True)
        self.thread.start()
        return self

    def sample(self):
        while True:
            stopping = self.stop.wait(DISK_SAMPLE_SECONDS)
            self.lowest = min(self.lowest, self.free())
            if stopping:
                return

    def __exit__(self, *exc):
        self.stop.set()
        self.thread.join(WATCH_JOIN_SECONDS)
        if self.thread.is_alive():
            self.complete, self.lowest = False, 0


def real_failures(failures: list, lowest_free: int) -> list:
    """Drops disk-full messages when the disk kept room all along: those come from the product under review."""
    if lowest_free >= DISK_LOW:
        return [f for f in failures if not DISK_FAILURE.search(f)]
    return failures


def trust(codex_home: Path, case_dir: Path) -> None:
    with (codex_home / "config.toml").open("a", encoding="utf-8") as handle:
        handle.write(f'\n[projects.{json.dumps(str(case_dir))}]\ntrust_level = "trusted"\n')


def new_attempt(plan: list) -> str:
    used = {row["attempt"] for row in plan}
    while (attempt := secrets.token_hex(3)) in used:
        pass
    return attempt


def session_files(codex_home: Path) -> dict:
    """Codex's session logs (the reviewer subagents' commands) with their size and modification time."""
    folder = codex_home / "sessions"
    return {p: (p.stat().st_size, p.stat().st_mtime_ns) for p in folder.rglob("*.jsonl")} if folder.is_dir() else {}


def remove_attempt(work: Path, attempt: str) -> None:
    for path in (work / "cases" / attempt, work / "cases" / f"{attempt}.build.json", work / "logs" / attempt):
        remove(path)


def sweep(work: Path, plan: list) -> None:
    """Removes the folders of attempts that never got a plan row, such as one killed with its process."""
    planned = {row["attempt"] for row in plan}
    for folder in (work / "cases", work / "logs"):
        if folder.is_dir():
            for path in folder.iterdir():
                if path.name.removesuffix(".build.json") not in planned:
                    remove(path)


def reviewer_settings(telemetry) -> dict:
    """The first reviewer's model and effort; the wrapper reports unavailable telemetry as a string, not a map."""
    reviewers = telemetry.get("reviewers") if isinstance(telemetry, dict) else None
    first = reviewers[0] if isinstance(reviewers, list) and reviewers else {}
    return first if isinstance(first, dict) else {}


def attempt_once(experiment, work, plan, slot, build, review) -> dict:
    """Builds a fresh case, reviews it and checks the run; returns its plan row. An interrupted attempt is removed."""
    cid, variant, run_no = slot
    home = work / "codex-home"
    attempt = new_attempt(plan)
    case_dir, logs = work / "cases" / attempt, work / "logs" / attempt
    try:
        case_dir.mkdir(parents=True)
        logs.mkdir(parents=True)
        case = experiment.cases[cid]
        built = build(experiment, case, variant, case_dir)
        (case_dir.parent / f"{attempt}.build.json").write_text(json.dumps(built), encoding="utf-8")
        trust(home, case_dir)
        before = session_files(home)
        started, clock = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), time.time()
        with FreeSpaceWatch(work) as watch:
            result = review(experiment, case, case_dir, home, logs)
        seconds = round(time.time() - clock)
        # Runs are sequential, so the reviewer sessions this review created or changed are its own.
        sessions = [p for p, stamp in session_files(home).items() if before.get(p) != stamp]
        if result.get("status") not in ("approved", "findings"):
            reason = f"wrapper {result.get('status', 'error')}: {result.get('message', '')}".strip()
        elif failures := real_failures(environment_failures([*logs.glob("*.jsonl"), *sessions]), watch.lowest):
            reason = f"environment failure: {failures[0]}"
        else:
            reason = ""
    except BaseException:
        remove_attempt(work, attempt)
        raise
    finally:
        # The compiled target/ is tens of GB and no part of the review; the report stays for packaging.
        remove(case_dir / "target")
    reviewer = reviewer_settings(result.get("telemetry"))
    return {"attempt": attempt, "case": cid, "variant": variant, "run": run_no,
            "status": "invalid" if reason else "valid", "reason": reason, "start": started, "seconds": seconds,
            "base": built["base"], "head": built["head"], "wrapper_status": result.get("status", ""),
            "open_findings": len(result.get("openFindings") or []),
            "model": reviewer.get("model", ""), "effort": reviewer.get("effort", "")}


def check_inputs(experiment: Experiment, work: Path) -> None:
    """Refuses to mix runs of different inputs under the same slot labels."""
    if not (work / INPUTS).is_file():
        raise ExperimentError(f"The experiment is not prepared: run prepare first ({work})")
    stored = json.loads((work / INPUTS).read_text(encoding="utf-8"))
    current = experiment.inputs()
    if stored != current:
        changed = [k for k in current if stored.get(k) != current[k]]
        raise ExperimentError(f"The experiment's inputs changed since prepare ({', '.join(changed)}): its runs "
                              f"would not be comparable. Describe the change as a new experiment.")


def run(experiment: Experiment, work: Path, build=build_case, review=review_case) -> int:
    check_inputs(experiment, work)
    plan_path = work / PLAN
    plan = read_table(plan_path)
    sweep(work, plan)
    done = {(r["case"], r["variant"], r["run"]) for r in plan if r["status"] == "valid"}
    pending = [s for s in slots(experiment) if s not in done]
    random.SystemRandom().shuffle(pending)
    ran, left = 0, 0
    for slot in pending:
        valid, tries = False, 0
        while not valid and tries < MAX_ATTEMPTS:
            check_workdir(work, MIN_FREE)
            row = attempt_once(experiment, work, plan, slot, build, review)
            plan.append(row)
            write_table(plan_path, PLAN_FIELDS, plan)
            valid, tries, ran = row["status"] == "valid", tries + 1, ran + 1
            print(f"attempt {row['attempt']}: {'valid' if valid else 'invalid: ' + row['reason']} "
                  f"({row['seconds']} s)")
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
    check_inputs(experiment, work)
    if (work / KEY).exists() or any(re.fullmatch(r"R\d+\.md", p.name) for p in experiment.folder.iterdir()):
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


def discard_reports(experiment: Experiment, work: Path, reports: list) -> None:
    check_inputs(experiment, work)
    if not reports:
        raise ExperimentError("Name the reports to discard, such as R3")
    if (experiment.folder / RESULTS).exists():
        raise ExperimentError(f"The experiment is already revealed: {experiment.folder / RESULTS}")
    if not (work / KEY).is_file():
        raise ExperimentError(f"The reports are not packaged yet: {work / KEY} is missing")
    key = read_table(work / KEY)
    attempts = {k["report"]: k["attempt"] for k in key}
    unknown = [r for r in reports if r not in attempts]
    if unknown:
        raise ExperimentError(f"Unknown reports: {', '.join(unknown)}")
    chosen = {attempts[r] for r in reports}
    plan = read_table(work / PLAN)
    for row in plan:
        if row["attempt"] in chosen:
            row["status"], row["reason"] = "invalid", DISCARDED
    write_table(work / PLAN, PLAN_FIELDS, plan)
    # Numbers are drawn again by the next package, so every report, the key and the adjudication go.
    for path in experiment.folder.iterdir():
        if re.fullmatch(r"R\d+\.md", path.name) or path.name in (ADJUDICATION, ADJUDICATION_NOTES):
            path.unlink()
    (work / KEY).unlink()
    print(f"Discarded {len(chosen)} reports; run, package and adjudicate again")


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
    check_inputs(experiment, work)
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
    parser.add_argument("command", choices=("prepare", "run", "status", "package", "reveal", "discard"))
    parser.add_argument("experiment")
    parser.add_argument("reports", nargs="*", help="discard: the blind reports, such as R3")
    parser.add_argument("--workdir", type=Path)
    args = parser.parse_args()
    if args.reports and args.command != "discard":
        parser.error("only discard takes report names")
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
        elif args.command == "discard":
            discard_reports(experiment, work, args.reports)
        else:
            reveal(experiment, work)
    except ExperimentError as error:
        print(error, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
