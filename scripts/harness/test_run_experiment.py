"""Tests of run_experiment.py: the work folder checks, the runs, the environment failure check, the key and the reveal."""

import contextlib
import csv
import io
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import run_experiment as rx  # noqa: E402

BENCH = (
    "case_id\tkind\tfeature\tfinding_ref\tbase\thead\tpaths\texpected\tforbid\n"
    "P1\tmissed\tfeat-one\tref\tb1\th1\tscripts/docs\tthe expected finding\tterm one ; term two\n"
    "P3\tknown-fp\tfeat-three\tref\tb3\th3\t\tnot reported\tterm three\n"
)
HASH = "0123456789abcdef0123456789abcdef01234567"


def table(path: Path) -> list:
    with path.open(encoding="utf-8", newline="") as handle:
        return list(csv.DictReader(handle, delimiter="\t"))


def quiet(call, *args, **kwargs):
    """Runs a call and returns what it printed with its result."""
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        result = call(*args, **kwargs)
    return out.getvalue(), result


class Fixture(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="run-experiment-test-"))
        self.addCleanup(lambda: rx.remove(self.tmp))
        # The scratch folder is under /tmp, which the work folder check refuses by design (WorkFolderTests).
        patcher = mock.patch.object(rx, "check_workdir")
        patcher.start()
        self.addCleanup(patcher.stop)
        self.repo = self.tmp / "repo"
        self.exp = self.repo / "docs/methodology/harness-experiments/E9"
        self.exp.mkdir(parents=True)
        (self.repo / "docs/methodology/review-bench.tsv").write_text(BENCH, encoding="utf-8")
        (self.repo / "docs/methodology/harness-candidates").mkdir(parents=True)
        (self.repo / "docs/methodology/harness-candidates/c.patch").write_text("patch", encoding="utf-8")
        self.work = self.tmp / "work"
        self.home = self.tmp / "codex-source"
        (self.home / "skills/one").mkdir(parents=True)
        (self.home / "skills/one/SKILL.md").write_text("skill", encoding="utf-8")
        (self.home / "AGENTS.md").write_text("global", encoding="utf-8")
        (self.home / "auth.json").write_text("{}", encoding="utf-8")
        (self.home / "config.toml").write_text(
            '[agents]\nmax_depth = 2\nenabled = true\nname = "x"\n\n[agents.extra]\nx = 1\n\n'
            '[mcp_servers.engram]\ncommand = "engram"\n',
            encoding="utf-8")

    def experiment(self, **fields):
        spec = {"harness": "abc", "candidate": "docs/methodology/harness-candidates/c.patch",
                "cases": ["P1", "P3"], "runs": 2}
        spec.update(fields)
        (self.exp / "experiment.json").write_text(json.dumps(spec), encoding="utf-8")
        return rx.load_experiment(self.repo, self.exp)

    def prepare(self, **fields):
        experiment = self.experiment(**fields)
        quiet(rx.prepare, experiment, self.work, self.home)
        return experiment


class WorkFolderTests(unittest.TestCase):
    MOUNTS = "tmpfs /tmp tmpfs rw 0 0\n/dev/sda2 / ext4 rw 0 0\ntmpfs /dev/shm tmpfs rw 0 0\n"

    def test_a_folder_under_tmp_is_refused(self):
        with self.assertRaisesRegex(rx.ExperimentError, "/tmp"):
            rx.check_workdir(Path("/tmp/exp"), 0, mounts="")

    def test_a_folder_on_tmpfs_is_refused(self):
        with self.assertRaisesRegex(rx.ExperimentError, "tmpfs"):
            rx.check_workdir(Path("/dev/shm/exp"), 0, mounts=self.MOUNTS)

    def test_the_mount_is_the_longest_matching_prefix(self):
        self.assertEqual(rx.mount_type(Path("/dev/shm/a"), self.MOUNTS), "tmpfs")
        self.assertEqual(rx.mount_type(Path("/home/me/a"), self.MOUNTS), "ext4")
        self.assertEqual(rx.mount_type(Path("/tmpx/a"), self.MOUNTS), "ext4")

    def test_a_folder_with_too_little_free_space_is_refused(self):
        with tempfile.TemporaryDirectory() as scratch:
            with self.assertRaisesRegex(rx.ExperimentError, "GiB free"):
                rx.check_workdir(Path(scratch) / "exp", 1 << 60, mounts="", forbidden=())
            rx.check_workdir(Path(scratch) / "exp", 0, mounts="", forbidden=())


class ExperimentTests(Fixture):
    def test_the_slots_cover_every_case_variant_and_run(self):
        experiment = self.experiment()
        self.assertEqual(experiment.variants, ("A", "B"))
        slots = rx.slots(experiment)
        self.assertEqual(len(slots), 2 * 2 * 2)
        self.assertEqual(len(set(slots)), len(slots))

    def test_without_a_candidate_only_the_current_harness_runs(self):
        experiment = self.experiment(candidate=None, runs=3)
        self.assertEqual(experiment.variants, ("A",))
        self.assertEqual(len(rx.slots(experiment)), 2 * 3)

    def test_an_invalid_experiment_is_refused(self):
        for fields, message in (({"cases": ["P7"]}, "P7"), ({"runs": 0}, "runs"), ({"cases": []}, "cases"),
                                ({"candidate": "missing.patch"}, "missing.patch"), ({"harness": ""}, "harness")):
            with self.subTest(fields=fields), self.assertRaisesRegex(rx.ExperimentError, message):
                self.experiment(**fields)

    def test_the_bench_row_gives_the_case_inputs(self):
        case = self.experiment().cases["P1"]
        self.assertEqual((case.base, case.head, case.feature, case.paths, case.forbid),
                         ("b1", "h1", "feat-one", "scripts/docs", ["term one", "term two"]))

    def test_prepare_writes_a_clean_codex_home_and_prints_no_variant(self):
        experiment = self.experiment()
        out, _ = quiet(rx.prepare, experiment, self.work, self.home)
        home = self.work / "codex-home"
        self.assertEqual((home / "AGENTS.md").read_text(encoding="utf-8"), "global")
        self.assertTrue((home / "skills/one/SKILL.md").is_file())
        self.assertEqual((home / "auth.json").resolve(), (self.home / "auth.json").resolve())
        config = (home / "config.toml").read_text(encoding="utf-8")
        self.assertIn("max_depth = 2", config)
        self.assertIn('name = "x"', config)
        self.assertNotIn("mcp_servers", config)
        self.assertEqual(rx.tomllib.loads(config), {"agents": {"max_depth": 2, "enabled": True, "name": "x"}})
        self.assertEqual(len(table(self.work / rx.PLAN)), 0)
        self.assertNotRegex(out, r"\b[AB]\b")


def fake_build(failures=()):
    """A build that makes an empty case and a review that writes a report, failing the listed attempts first."""
    calls = []

    def build(experiment, case, variant, out):
        calls.append(("build", case.id, variant, out.name))
        (out / "docs/reviews/f").mkdir(parents=True)
        return {"base": HASH, "head": HASH[::-1]}

    def review(experiment, case, case_dir, codex_home, logs):
        calls.append(("review", case.id, case_dir.name))
        (case_dir / "docs/reviews/f/2026-12-13-code.md").write_text(
            f"Range {HASH}..{HASH[::-1]} in {case_dir} and /home/someone/x\nShort {HASH[:9]} and {HASH[::-1][:7]}.\n",
            encoding="utf-8")
        failed = len([c for c in calls if c[0] == "review"]) in failures
        output = "error: No space left on device (os error 28)" if failed else "ok"
        (logs / "events.jsonl").write_text(
            json.dumps({"type": "item.completed", "item": {"type": "command_execution", "exit_code": 101 if failed
                        else 0, "aggregated_output": output}}) + "\n"
            + json.dumps({"type": "turn.completed", "usage": {"input_tokens": 10, "cached_input_tokens": 4,
                                                              "output_tokens": 2}}) + "\n",
            encoding="utf-8")
        return {"status": "findings", "openFindings": ["R1"],
                "telemetry": {"reviewers": [{"model": "m", "effort": "high"}]}}

    return calls, build, review


class RunTests(Fixture):
    def test_every_slot_runs_once_from_a_fresh_case(self):
        experiment = self.prepare()
        calls, build, review = fake_build()
        out, code = quiet(rx.run, experiment, self.work, build=build, review=review)
        self.assertEqual(code, 0)
        plan = table(self.work / rx.PLAN)
        self.assertEqual(len(plan), 8)
        self.assertTrue(all(row["status"] == "valid" for row in plan))
        builds = [c[3] for c in calls if c[0] == "build"]
        self.assertEqual(len(set(builds)), 8)
        for line in out.splitlines():
            self.assertRegex(line, r"^(attempt [0-9a-f]{6}: valid \(\d+ s\)|ran 8 attempts; 0 slots left)$")
        config = (self.work / "codex-home/config.toml").read_text(encoding="utf-8")
        self.assertEqual(config.count('trust_level = "trusted"'), 8)
        out, code = quiet(rx.run, experiment, self.work, build=build, review=review)
        self.assertEqual((code, len(table(self.work / rx.PLAN))), (0, 8))

    def test_an_environment_failure_is_rerun_from_a_new_case(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build(failures=(1,))
        out, code = quiet(rx.run, experiment, self.work, build=build, review=review)
        self.assertEqual(code, 0)
        plan = table(self.work / rx.PLAN)
        self.assertEqual([row["status"] for row in plan], ["invalid", "valid"])
        self.assertIn("os error 28", plan[0]["reason"])
        self.assertNotEqual(plan[0]["attempt"], plan[1]["attempt"])
        self.assertIn("invalid: environment failure", out)

    def test_a_slot_that_keeps_failing_stops_the_run(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build(failures=range(1, 10))
        out, code = quiet(rx.run, experiment, self.work, build=build, review=review)
        self.assertEqual(code, 1)
        self.assertEqual(len(table(self.work / rx.PLAN)), rx.MAX_ATTEMPTS)
        self.assertIn("1 slots left", out)

    def test_a_wrapper_error_is_an_invalid_run(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build()
        quiet(rx.run, experiment, self.work, build=build,
              review=lambda *args: {"status": "error", "message": "timed out"})
        row = table(self.work / rx.PLAN)[0]
        self.assertEqual((row["status"], row["reason"]), ("invalid", "wrapper error: timed out"))


class EnvironmentFailureTests(unittest.TestCase):
    def failure(self, *records):
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "events.jsonl"
            path.write_text("\n".join(json.dumps(r) for r in records) + "\n\nnot json\n", encoding="utf-8")
            return rx.environment_failure([path])

    def command(self, exit_code, output):
        return {"type": "item.completed",
                "item": {"type": "command_execution", "exit_code": exit_code, "aggregated_output": output}}

    def tool_output(self, text):
        return {"type": "response_item", "payload": {"type": "custom_tool_call_output", "output": text}}

    def test_a_failed_command_naming_an_environment_failure_is_found(self):
        for text in ("No space left on device (os error 28)", "Disk quota exceeded", "Cannot allocate memory",
                     "memory allocation of 4096 bytes failed", "Too many open files (os error 24)",
                     "process didn't exit successfully (signal: 9, SIGKILL: kill)"):
            with self.subTest(text=text):
                self.assertIn(text.split(" (")[0], self.failure(self.command(101, f"cargo test\n{text}\n")))

    def test_a_successful_command_is_not_a_failure(self):
        self.assertIsNone(self.failure(self.command(0, "sys.rs maps ENOSPC: No space left on device")))

    def test_product_error_names_are_not_environment_failures(self):
        self.assertIsNone(self.failure(self.command(101, "test disk_full ... FAILED: Err(DiskFull) ENOSPC")))

    def test_a_reviewer_tool_output_with_a_failed_exit_is_checked(self):
        failed = self.tool_output('Output:\n{"exit_code":101}\nerror: No space left on device (os error 28)')
        self.assertIn("No space left on device", self.failure(failed))
        self.assertIsNone(self.failure(self.tool_output('{"exit_code":0}\nNo space left on device')))
        self.assertIn("Too many open files",
                      self.failure(self.tool_output("Process exited with code 1\nToo many open files")))


class PackageAndRevealTests(Fixture):
    def setUp(self):
        super().setUp()
        self.experiment_ = self.prepare(runs=1)
        calls, build, review = fake_build()
        quiet(rx.run, self.experiment_, self.work, build=build, review=review)

    def adjudicate(self, rows):
        header = "report\texpected\tother_valid\tfalse_positives\tpending\tevidence\n"
        (self.exp / rx.ADJUDICATION).write_text(header + "".join("\t".join(r) + "\n" for r in rows), encoding="utf-8")

    def test_package_blinds_the_reports_and_prints_no_key(self):
        out, _ = quiet(rx.package, self.experiment_, self.work)
        reports = sorted(self.exp.glob("R*.md"))
        self.assertEqual([r.name for r in reports], ["R1.md", "R2.md", "R3.md", "R4.md"])
        for report in reports:
            text = report.read_text(encoding="utf-8")
            self.assertNotIn(HASH, text)
            self.assertNotIn(str(self.work), text)
            self.assertNotIn("/home/someone", text)
            self.assertIn("<base>..<head> in <case> and <path>", text)
            self.assertIn("Short <base> and <head>.", text)
        self.assertRegex(reports[0].read_text(encoding="utf-8"), r"^<!-- Blind report R1 of case P1;")
        self.assertRegex(reports[2].read_text(encoding="utf-8"), r"^<!-- Blind report R3 of case P3;")
        self.assertEqual(out.strip(), f"Packaged 4 blind reports in {self.exp}")
        key = table(self.work / rx.KEY)
        self.assertEqual(sorted((k["case"], k["variant"]) for k in key),
                         [("P1", "A"), ("P1", "B"), ("P3", "A"), ("P3", "B")])
        self.assertEqual(key[0]["input_tokens"], "10")
        with self.assertRaisesRegex(rx.ExperimentError, "already"):
            rx.package(self.experiment_, self.work)

    def test_package_refuses_a_slot_without_a_valid_run(self):
        plan = self.work / rx.PLAN
        rows = table(plan)
        rows[0]["status"] = "invalid"
        rx.write_table(plan, rx.PLAN_FIELDS, rows)
        with self.assertRaisesRegex(rx.ExperimentError, "1 slots have no valid run"):
            rx.package(self.experiment_, self.work)

    def test_reveal_refuses_an_incomplete_or_invalid_adjudication(self):
        quiet(rx.package, self.experiment_, self.work)
        with self.assertRaisesRegex(rx.ExperimentError, "no adjudication"):
            rx.reveal(self.experiment_, self.work)
        self.adjudicate([["R1", "detected", "0", "0", "0", "a.rs:1"]])
        with self.assertRaisesRegex(rx.ExperimentError, "R2, R3, R4"):
            rx.reveal(self.experiment_, self.work)
        for row, message in ((["R1", "avoided", "0", "0", "0", "e"], "R1.*avoided"),
                             (["R3", "detected", "0", "0", "0", "e"], "R3.*detected"),
                             (["R1", "missed", "-1", "0", "0", "e"], "R1.*other_valid"),
                             (["R1", "missed", "0", "0", "0", ""], "R1.*evidence")):
            rows = [row] + [[r, "missed" if r == "R2" else "avoided", "0", "0", "0", "e"]
                            for r in ("R2", "R3", "R4") if r != row[0]]
            self.adjudicate(rows)
            with self.subTest(row=row), self.assertRaisesRegex(rx.ExperimentError, message):
                rx.reveal(self.experiment_, self.work)
        self.assertFalse((self.exp / rx.RESULTS).exists())

    def test_reveal_joins_the_adjudication_with_the_key(self):
        quiet(rx.package, self.experiment_, self.work)
        key = {k["report"]: k for k in table(self.work / rx.KEY)}
        rows = []
        for report, k in key.items():
            expected = ("detected" if k["variant"] == "B" else "missed") if k["case"] == "P1" else "avoided"
            rows.append([report, expected, "1", "0" if k["variant"] == "A" else "2", "0", "file.rs:10"])
        self.adjudicate(rows)
        out, _ = quiet(rx.reveal, self.experiment_, self.work)
        results = (self.exp / rx.RESULTS).read_text(encoding="utf-8")
        self.assertIn("| P1 | A | 1 | missed 1 | 1 | 0 |", results)
        self.assertIn("| P1 | B | 1 | detected 1 | 1 | 2 |", results)
        self.assertIn("| P3 | A | 1 | avoided 1 | 1 | 0 |", results)
        self.assertIn(out, results)
        self.assertEqual(sorted(k["report"] for k in table(self.exp / rx.KEY)), ["R1", "R2", "R3", "R4"])


if __name__ == "__main__":
    unittest.main()
