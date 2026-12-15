"""Tests of run_experiment.py: work folder checks, runs, the environment failure check, the key and the reveal."""

import contextlib
import csv
import io
import json
import re
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import build_case  # noqa: E402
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
        # The disk is reported full unless a test says otherwise, so a disk-full message counts as a failure.
        for name, value in (("check_workdir", None), ("disk_free", 0)):
            patcher = mock.patch.object(rx, name, return_value=value)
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
        spec = {"harness": "a" * 40, "candidate": "docs/methodology/harness-candidates/c.patch",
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
            with self.assertRaisesRegex(rx.ExperimentError, "GiB libres"):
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
                                ({"candidate": "missing.patch"}, "missing.patch"), ({"harness": ""}, "harness"),
                                ({"harness": "main"}, "hash completo")):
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

    def test_a_failed_prepare_leaves_nothing_behind(self):
        experiment = self.experiment()
        (self.home / "config.toml").write_text("[agents\n", encoding="utf-8")
        with self.assertRaisesRegex(rx.ExperimentError, "config.toml"):
            rx.prepare(experiment, self.work, self.home)
        self.assertFalse((self.work / "codex-home").exists())
        (self.home / "config.toml").unlink()
        (self.home / "auth.json").unlink()
        with self.assertRaisesRegex(rx.ExperimentError, "auth.json"):
            rx.prepare(experiment, self.work, self.home)
        self.assertFalse((self.work / "codex-home").exists())
        (self.home / "auth.json").write_text("{}", encoding="utf-8")
        with mock.patch.object(rx.shutil, "copytree", side_effect=OSError("disk error")), \
                self.assertRaisesRegex(OSError, "disk error"):
            rx.prepare(experiment, self.work, self.home)
        self.assertFalse((self.work / "codex-home").exists())
        write_text = Path.write_text

        def partial_inputs(path, text, **kwargs):
            if path.name == rx.INPUTS:
                write_text(path, text[:5], **kwargs)
                raise OSError("disk error")
            return write_text(path, text, **kwargs)

        with mock.patch.object(Path, "write_text", partial_inputs), self.assertRaisesRegex(OSError, "disk error"):
            rx.prepare(experiment, self.work, self.home)
        self.assertEqual(sorted(p.name for p in self.work.iterdir()), [])
        quiet(rx.prepare, experiment, self.work, self.home)
        self.assertEqual((self.work / "codex-home/config.toml").read_text(encoding="utf-8"), "[agents]\n")

    def test_prepare_refuses_files_it_did_not_write_and_keeps_them(self):
        # The candidate kept where prepare freezes its copy, or a file a crashed run left: prepare owns neither.
        for name in (rx.FROZEN_CANDIDATE, rx.PLAN, rx.INPUTS):
            with self.subTest(name=name):
                rx.remove(self.work)
                self.work.mkdir(parents=True)
                existing = self.work / name
                existing.write_text("operator file", encoding="utf-8")
                experiment = self.experiment(candidate=str(existing) if name == rx.FROZEN_CANDIDATE else
                                             "docs/methodology/harness-candidates/c.patch")
                with self.assertRaisesRegex(rx.ExperimentError, re.escape(str(existing))):
                    rx.prepare(experiment, self.work, self.home)
                self.assertEqual(existing.read_text(encoding="utf-8"), "operator file")
                self.assertFalse((self.work / "codex-home").exists())


class ReviewCaseTests(Fixture):
    """The wrapper call, with subprocess.run replaced so the test runs on any platform and starts no Codex."""

    def setUp(self):
        super().setUp()
        self.case_dir = self.work / "cases/abc123"
        self.logs = self.work / "logs/abc123"
        for path in (self.case_dir, self.logs):
            path.mkdir(parents=True)
        (self.work / "cases/abc123.build.json").write_text(json.dumps({"base": "b", "head": "h"}), encoding="utf-8")
        self.case = self.experiment().cases["P1"]

    def review(self, outcome, start_error=None, drain_hangs=False):
        """Reviews with a fake wrapper process whose communicate returns outcome as stdout, or raises it."""
        calls, killed = [], []

        class Process:
            pid = 4242

            def __init__(self, command, **kwargs):
                if start_error:
                    raise start_error
                calls.append((command, kwargs))
                self.ended = False

            returncode = 3

            def communicate(self, timeout=None):
                if self.ended:
                    if drain_hangs:
                        # A descendant that left the group still holds the pipes: draining them would block.
                        raise rx.subprocess.TimeoutExpired("pwsh", timeout)
                    return "", "partial stderr"
                if isinstance(outcome, BaseException):
                    raise outcome
                return outcome, "warning"

        def kill(process):
            killed.append(process.pid)
            process.ended = True

        with mock.patch.object(rx.subprocess, "Popen", Process), mock.patch.object(rx, "kill_tree", kill):
            try:
                result = rx.review_case(self.experiment(), self.case, self.case_dir, self.work / "home", self.logs)
            except BaseException as error:
                result = error
        return result, calls, killed

    def test_the_wrapper_gets_the_case_range_feature_paths_and_codex_home(self):
        log_dir = self.tmp / "wrapper-logs"
        log_dir.mkdir()
        (log_dir / "events.jsonl").write_text("{}", encoding="utf-8")
        result, calls, killed = self.review(json.dumps({"status": "findings", "logDir": str(log_dir)}))
        command, kwargs = calls[0]
        self.assertEqual(command[:3], [rx.PWSH, "-NoProfile", "-File"])
        self.assertEqual(command[4:], ["-Repo", str(self.case_dir), "-Range", "b..h", "-Feature", "feat-one",
                                       "-Paths", "scripts/docs"])
        self.assertEqual(kwargs["env"]["CODEX_HOME"], str(self.work / "home"))
        self.assertEqual(kwargs["start_new_session"], rx.os.name == "posix")
        self.assertEqual(killed, [])
        self.assertEqual(result["status"], "findings")
        self.assertTrue((self.logs / "events.jsonl").is_file())
        self.assertEqual((self.logs / "wrapper.err").read_text(encoding="utf-8"), "warning")

    def test_a_wrapper_that_gives_no_review_is_an_error_result(self):
        result, _, _ = self.review("not json")
        self.assertEqual((result["status"], result["message"]), ("error", "sin resultado JSON (salida 3)"))
        result, _, _ = self.review("", start_error=FileNotFoundError("pwsh"))
        self.assertEqual(result["status"], "error")
        self.assertIn("no se puede ejecutar el wrapper", result["message"])

    def test_a_hung_wrapper_is_stopped_with_everything_it_started(self):
        result, _, killed = self.review(rx.subprocess.TimeoutExpired("pwsh", rx.WRAPPER_TIMEOUT))
        self.assertEqual(killed, [4242])
        self.assertEqual(result["status"], "error")
        self.assertIn("no terminó", result["message"])
        self.assertEqual((self.logs / "wrapper.err").read_text(encoding="utf-8"), "partial stderr")

    def test_a_hung_wrapper_whose_pipes_stay_open_still_ends_the_attempt(self):
        result, _, killed = self.review(rx.subprocess.TimeoutExpired("pwsh", 1), drain_hangs=True)
        self.assertEqual((killed, result["status"]), ([4242], "error"))
        self.assertEqual((self.logs / "wrapper.err").read_text(encoding="utf-8"), "")

    def test_an_interrupted_review_stops_the_wrapper_tree(self):
        result, _, killed = self.review(KeyboardInterrupt())
        self.assertIsInstance(result, KeyboardInterrupt)
        self.assertEqual(killed, [4242])


class KillTreeTests(unittest.TestCase):
    @unittest.skipUnless(Path("/proc/self/stat").is_file(), "needs POSIX process groups and /proc to see the process")
    def test_the_wrapper_and_the_processes_it_started_are_stopped(self):
        # The grandchild keeps none of this process's pipes, so a kill_tree that misses it fails here instead of
        # hanging whoever reads the test output; the cleanup stops it either way.
        process = rx.subprocess.Popen(["sh", "-c", "sleep 300 </dev/null >/dev/null 2>&1 & echo $!; wait"],
                                      stdout=rx.subprocess.PIPE, text=True, start_new_session=True)
        grandchild = int(process.stdout.readline())
        self.addCleanup(lambda: alive(grandchild) and rx.os.kill(grandchild, rx.signal.SIGKILL))
        rx.kill_tree(process)
        process.stdout.close()
        self.assertIsNotNone(process.returncode)
        # The grandchild is reaped by init, not by this process, so its end is observed with a deadline.
        deadline = rx.time.monotonic() + 10
        while rx.time.monotonic() < deadline and alive(grandchild):
            rx.time.sleep(0.01)
        self.assertFalse(alive(grandchild))


class KillTreeDeadlineTests(unittest.TestCase):
    def test_a_wrapper_that_does_not_exit_after_the_kill_does_not_block(self):
        class Process:
            pid = 4242

            def wait(self, timeout=None):
                self.timeout = timeout
                raise rx.subprocess.TimeoutExpired("pwsh", timeout)

        process = Process()
        with mock.patch.object(rx.os, "killpg", create=True) as killpg, mock.patch.object(rx.subprocess, "run"):
            rx.kill_tree(process)
        self.assertEqual(process.timeout, rx.DRAIN_SECONDS)
        if rx.os.name == "posix":
            killpg.assert_called_once_with(4242, rx.signal.SIGKILL)


def alive(pid: int) -> bool:
    try:
        state = Path(f"/proc/{pid}/stat").read_text().split(")")[-1].split()[0]
    except OSError:
        return False
    return state != "Z"


class MainTests(unittest.TestCase):
    def test_the_help_is_in_spanish(self):
        for script in (Path(rx.__file__), Path(rx.__file__).with_name("build_case.py")):
            done = rx.subprocess.run([sys.executable, "-I", str(script), "--help"], capture_output=True, text=True)
            with self.subTest(script=script.name):
                self.assertEqual(done.returncode, 0)
                # argparse wraps the description, so compare with the line breaks folded.
                folded = " ".join(done.stdout.split())
                self.assertIn(rx.HELP if script.name == "run_experiment.py" else build_case.HELP, folded)
                self.assertNotIn("experiment end to end", done.stdout)
                self.assertNotIn("Build the isolated", done.stdout)

    def test_report_names_are_only_for_discard(self):
        done = rx.subprocess.run([sys.executable, "-I", str(Path(rx.__file__)), "status", "E1", "R3"],
                                 capture_output=True, text=True)
        self.assertEqual(done.returncode, 2)
        self.assertIn("solo discard admite nombres de informes", done.stderr)

    def test_an_unknown_experiment_exits_2_with_its_reason(self):
        done = rx.subprocess.run([sys.executable, "-I", str(Path(rx.__file__)), "status", "no-such-experiment"],
                                 capture_output=True, text=True)
        self.assertEqual(done.returncode, 2)
        self.assertIn("no-such-experiment", done.stderr)
        self.assertEqual(done.stdout, "")


def fake_build(failures=(), session_failures=()):
    """A build that makes an empty case and a review that writes a report, failing the listed attempts.

    A review in failures logs a failed command that ran out of disk; one in session_failures logs, in a reviewer
    session file, a failed command that ran out of file handles."""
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
        number = len([c for c in calls if c[0] == "review"])
        failed = number in failures
        (case_dir / "target/debug").mkdir(parents=True)
        if number in session_failures:
            (codex_home / "sessions").mkdir(exist_ok=True)
            (codex_home / "sessions" / f"s{number}.jsonl").write_text(json.dumps(
                {"payload": {"type": "function_call_output",
                             "output": "Process exited with code 1\nToo many open files"}}),
                encoding="utf-8")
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
            self.assertRegex(line,
                             r"^(intento [0-9a-f]{6}: válido \(\d+ s\)|8 intentos ejecutados; quedan 0 combinaciones)$")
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
        self.assertIn("inválido: fallo del entorno", out)

    def test_a_slot_that_keeps_failing_stops_the_run_and_a_later_run_retries_it(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build(failures=range(1, 10))
        out, code = quiet(rx.run, experiment, self.work, build=build, review=review)
        self.assertEqual(code, 1)
        self.assertEqual(len(table(self.work / rx.PLAN)), rx.MAX_ATTEMPTS)
        self.assertIn("quedan 1 combinaciones", out)
        out, code = quiet(rx.run, experiment, self.work, build=build, review=review)
        self.assertEqual((code, len(table(self.work / rx.PLAN))), (1, 2 * rx.MAX_ATTEMPTS))

    def test_a_disk_full_message_with_free_disk_is_the_product_not_the_environment(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build(failures=(1,))
        with mock.patch.object(rx, "disk_free", return_value=rx.DISK_LOW):
            quiet(rx.run, experiment, self.work, build=build, review=review)
        self.assertEqual([row["status"] for row in table(self.work / rx.PLAN)], ["valid"])
        disk, other = "No space left on device", "Too many open files"
        self.assertEqual(rx.real_failures([disk, other], rx.DISK_LOW), [other])
        self.assertEqual(rx.real_failures([disk, other], rx.DISK_LOW - 1), [disk, other])

    def test_a_disk_that_filled_during_the_review_counts_even_once_freed(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build(failures=(1,))
        free, sampled_full = {"bytes": rx.DISK_LOW}, threading.Event()

        def disk_free(path):
            value = free["bytes"]
            if value < rx.DISK_LOW:
                sampled_full.set()
            return value

        def filling_review(*args):
            free["bytes"] = 0
            # Handshake: the watcher has seen the full disk before the build frees it again.
            self.assertTrue(sampled_full.wait(10))
            free["bytes"] = rx.DISK_LOW
            return review(*args)

        with mock.patch.object(rx, "disk_free", disk_free), mock.patch.object(rx, "DISK_SAMPLE_SECONDS", 0.001):
            quiet(rx.run, experiment, self.work, build=build, review=filling_review)
        plan = table(self.work / rx.PLAN)
        self.assertEqual([row["status"] for row in plan], ["invalid", "valid"])
        self.assertIn("No space left on device", plan[0]["reason"])

    def test_a_free_space_sample_that_fails_counts_as_a_full_disk_and_sampling_goes_on(self):
        sampler_calls, resumed = [], threading.Event()

        def disk_free(path):
            if threading.current_thread() is threading.main_thread():
                return rx.DISK_LOW
            sampler_calls.append(path)
            if len(sampler_calls) == 1:
                raise OSError("stat failed")
            resumed.set()
            return rx.DISK_LOW

        with mock.patch.object(rx, "disk_free", disk_free), mock.patch.object(rx, "DISK_SAMPLE_SECONDS", 0.001):
            with rx.FreeSpaceWatch(self.work) as watch:
                # Handshake: the sampler thread failed once and sampled again, so it survived the failure.
                self.assertTrue(resumed.wait(10))
        self.assertEqual(watch.lowest, 0)

    def test_a_stalled_free_space_sample_does_not_block_the_end_of_a_review(self):
        release, stalled = threading.Event(), threading.Event()
        self.addCleanup(release.set)

        def disk_free(path):
            if threading.current_thread() is threading.main_thread():
                return rx.DISK_LOW
            stalled.set()
            release.wait()
            return rx.DISK_LOW

        with mock.patch.object(rx, "disk_free", disk_free), mock.patch.object(rx, "DISK_SAMPLE_SECONDS", 0.001), \
                mock.patch.object(rx, "WATCH_JOIN_SECONDS", 0.05):
            with rx.FreeSpaceWatch(self.work) as watch:
                self.assertTrue(stalled.wait(10))
            self.assertFalse(watch.complete)
            self.assertEqual(watch.lowest, 0)
            # The stalled sample returns late, with room on the disk: it must not restore a passing value.
            release.set()
            watch.thread.join(10)
            self.assertFalse(watch.thread.is_alive())
            self.assertEqual((watch.complete, watch.lowest), (False, 0))

    def test_an_incomplete_free_space_watch_keeps_a_disk_full_failure(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build(failures=(1,))

        class Incomplete:
            def __init__(self, path):
                self.complete, self.lowest = False, rx.DISK_LOW

            def __enter__(self):
                return self

            def __exit__(self, *exc):
                pass

        with mock.patch.object(rx, "FreeSpaceWatch", Incomplete):
            quiet(rx.run, experiment, self.work, build=build, review=review)
        self.assertEqual([row["status"] for row in table(self.work / rx.PLAN)], ["invalid", "valid"])

    def test_a_reviewer_session_failure_written_during_the_run_counts(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build(session_failures=(1,))
        quiet(rx.run, experiment, self.work, build=build, review=review)
        plan = table(self.work / rx.PLAN)
        self.assertEqual([row["status"] for row in plan], ["invalid", "valid"])
        self.assertIn("Too many open files", plan[0]["reason"])

    def test_the_compiled_target_is_removed_and_the_report_kept(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build()
        quiet(rx.run, experiment, self.work, build=build, review=review)
        case_dir = self.work / "cases" / table(self.work / rx.PLAN)[0]["attempt"]
        self.assertFalse((case_dir / "target").exists())
        self.assertTrue((case_dir / "docs/reviews/f/2026-12-13-code.md").is_file())

    def test_an_interrupted_attempt_leaves_nothing_behind(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build()

        def interrupted(experiment, case, case_dir, codex_home, logs):
            (case_dir / "target").mkdir()
            raise KeyboardInterrupt

        def failing_build(experiment, case, variant, out):
            raise rx.ExperimentError("Building a case of P1 failed")

        for kwargs, error in (({"build": build, "review": interrupted}, KeyboardInterrupt),
                              ({"build": failing_build, "review": review}, rx.ExperimentError)):
            with self.subTest(error=error), self.assertRaises(error):
                rx.run(experiment, self.work, **kwargs)
            self.assertEqual(list((self.work / "cases").iterdir()), [])
            self.assertEqual(list((self.work / "logs").iterdir()), [])
            self.assertEqual(table(self.work / rx.PLAN), [])

    def test_folders_of_attempts_without_a_plan_row_are_swept(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        for path in (self.work / "cases/dead01/target", self.work / "logs/dead01"):
            path.mkdir(parents=True)
        (self.work / "cases/dead01.build.json").write_text("{}", encoding="utf-8")
        calls, build, review = fake_build()
        quiet(rx.run, experiment, self.work, build=build, review=review)
        attempt = table(self.work / rx.PLAN)[0]["attempt"]
        self.assertEqual(sorted(p.name for p in (self.work / "cases").iterdir()), [attempt, f"{attempt}.build.json"])
        self.assertEqual([p.name for p in (self.work / "logs").iterdir()], [attempt])

    def test_changed_inputs_stop_a_resume_but_more_runs_do_not(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build()
        quiet(rx.run, experiment, self.work, build=build, review=review)
        bench = self.repo / "docs/methodology/review-bench.tsv"
        changes = (
            ("bench row", lambda: bench.write_text(BENCH.replace("\th1\t", "\tcorrected\t"), encoding="utf-8")),
            ("harness", lambda: self.experiment(cases=["P1"], runs=1, candidate=None, harness="b" * 40)),
            ("candidate", lambda: self.experiment(cases=["P1"], runs=1)),
        )
        for name, change in changes:
            with self.subTest(change=name):
                change()
                changed = rx.load_experiment(self.repo, self.exp)
                for command in (lambda: rx.run(changed, self.work, build=build, review=review),
                                lambda: rx.package(changed, self.work),
                                lambda: rx.discard_reports(changed, self.work, ["R1"]),
                                lambda: rx.reveal(changed, self.work)):
                    with self.assertRaisesRegex(rx.ExperimentError, "entradas del experimento cambiaron"):
                        command()
                bench.write_text(BENCH, encoding="utf-8")
                self.experiment(cases=["P1"], runs=1, candidate=None)
        more = self.experiment(cases=["P1"], runs=2, candidate=None)
        out, code = quiet(rx.run, more, self.work, build=build, review=review)
        self.assertEqual((code, len(table(self.work / rx.PLAN))), (0, 2))

    def test_a_damaged_work_folder_is_refused_with_a_diagnostic(self):
        experiment = self.prepare(cases=["P1"], runs=1)
        inputs, frozen = self.work / rx.INPUTS, self.work / rx.FROZEN_CANDIDATE
        calls, build, review = fake_build()
        commands = (lambda: rx.run(experiment, self.work, build=build, review=review),
                    lambda: rx.package(experiment, self.work),
                    lambda: rx.discard_reports(experiment, self.work, ["R1"]),
                    lambda: rx.reveal(experiment, self.work))
        stored = inputs.read_text(encoding="utf-8")
        damages = (
            ("altered copy", lambda: frozen.write_text("edited", encoding="utf-8"), "copia congelada"),
            ("missing copy", frozen.unlink, "copia congelada"),
            ("truncated inputs", lambda: inputs.write_text(stored[:5], encoding="utf-8"), "No se puede leer"),
            ("inputs not an object", lambda: inputs.write_text("[]", encoding="utf-8"), "No se puede leer"),
            ("missing inputs", inputs.unlink, "incompleta"),
        )
        for name, damage, message in damages:
            with self.subTest(damage=name):
                damage()
                for command in commands:
                    with self.assertRaisesRegex(rx.ExperimentError, message):
                        command()
                inputs.write_text(stored, encoding="utf-8")
                frozen.write_text("patch", encoding="utf-8")
        self.assertEqual(calls, [])

    def test_every_build_uses_the_candidate_frozen_at_prepare(self):
        experiment = self.prepare(cases=["P1"], runs=2)
        source = self.repo / "docs/methodology/harness-candidates/c.patch"
        calls, build, review = fake_build()
        used = []

        def recording_build(experiment, case, variant, out):
            if variant == "B":
                used.append((experiment.candidate, experiment.candidate.read_text(encoding="utf-8")))
            return build(experiment, case, variant, out)

        def editing_review(*args):
            # Someone edits the patch in the middle of the experiment; the builds must not see it.
            source.write_text("edited " + str(len(calls)), encoding="utf-8")
            return review(*args)

        quiet(rx.run, experiment, self.work, build=recording_build, review=editing_review)
        self.assertEqual([text for _, text in used], ["patch", "patch"])
        self.assertTrue(all(path == self.work / rx.FROZEN_CANDIDATE for path, _ in used))

    def test_a_review_without_telemetry_is_kept(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build()

        def no_telemetry(*args):
            # The wrapper's documented fallback when it cannot read the session files.
            return {**review(*args), "telemetry": "no disponible: sessions folder missing"}

        out, code = quiet(rx.run, experiment, self.work, build=build, review=no_telemetry)
        row = table(self.work / rx.PLAN)[0]
        self.assertEqual((code, row["status"], row["model"], row["effort"]), (0, "valid", "", ""))

    def test_a_wrapper_error_is_an_invalid_run(self):
        experiment = self.prepare(cases=["P1"], runs=1, candidate=None)
        calls, build, review = fake_build()
        quiet(rx.run, experiment, self.work, build=build,
              review=lambda *args: {"status": "error", "message": "timed out"})
        row = table(self.work / rx.PLAN)[0]
        self.assertEqual((row["status"], row["reason"]), ("invalid", "el wrapper devolvió error: timed out"))


class EnvironmentFailureTests(unittest.TestCase):
    def failure(self, *records):
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "events.jsonl"
            path.write_text("\n".join(json.dumps(r) for r in records) + "\n\nnot json\n", encoding="utf-8")
            return "\n".join(rx.environment_failures([path])) or None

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
        self.assertEqual(out.strip(), f"Empaquetados 4 informes ciegos en {self.exp}")
        key = table(self.work / rx.KEY)
        self.assertEqual(sorted((k["case"], k["variant"]) for k in key),
                         [("P1", "A"), ("P1", "B"), ("P3", "A"), ("P3", "B")])
        self.assertEqual(key[0]["input_tokens"], "10")
        with self.assertRaisesRegex(rx.ExperimentError, "ya están empaquetados"):
            rx.package(self.experiment_, self.work)

    def test_package_ignores_other_files_of_the_experiment_folder(self):
        (self.exp / "README.md").write_text("notes", encoding="utf-8")
        quiet(rx.package, self.experiment_, self.work)
        self.assertEqual(len(list(self.exp.glob("R[0-9]*.md"))), 4)

    def test_discard_repeats_the_runs_of_reports_that_betray_them_without_showing_the_key(self):
        quiet(rx.package, self.experiment_, self.work)
        self.adjudicate([["R1", "missed", "0", "0", "0", "e"]])
        attempt = {k["report"]: k["attempt"] for k in table(self.work / rx.KEY)}["R2"]
        out, _ = quiet(rx.discard_reports, self.experiment_, self.work, ["R2"])
        self.assertEqual(out.strip(), "Descartados 1 informes; vuelva a ejecutar run y package y a adjudicar")
        self.assertNotIn(attempt, out)
        row = next(r for r in table(self.work / rx.PLAN) if r["attempt"] == attempt)
        self.assertEqual((row["status"], row["reason"]), ("invalid", rx.DISCARDED))
        self.assertFalse((self.work / rx.KEY).exists())
        self.assertEqual(sorted(p.name for p in self.exp.iterdir()), ["experiment.json"])
        calls, build, review = fake_build()
        out, code = quiet(rx.run, self.experiment_, self.work, build=build, review=review)
        self.assertEqual((code, len([c for c in calls if c[0] == "review"])), (0, 1))
        quiet(rx.package, self.experiment_, self.work)
        self.assertNotIn(attempt, {k["attempt"] for k in table(self.work / rx.KEY)})

    def test_discard_refuses_bad_requests_and_changes_nothing(self):
        with self.assertRaisesRegex(rx.ExperimentError, "no están empaquetados"):
            rx.discard_reports(self.experiment_, self.work, ["R1"])
        quiet(rx.package, self.experiment_, self.work)
        self.adjudicate([["R1", "missed", "0", "0", "0", "e"]])
        for reports, message in ((["R1", "R9"], "R9"), ([], "Indique los informes")):
            with self.subTest(reports=reports), self.assertRaisesRegex(rx.ExperimentError, message):
                rx.discard_reports(self.experiment_, self.work, reports)
        (self.exp / rx.RESULTS).write_text("results", encoding="utf-8")
        with self.assertRaisesRegex(rx.ExperimentError, "ya está revelado"):
            rx.discard_reports(self.experiment_, self.work, ["R1"])
        self.assertTrue((self.work / rx.KEY).is_file())
        self.assertEqual(len(list(self.exp.glob("R[0-9]*.md"))), 4)
        self.assertTrue((self.exp / rx.ADJUDICATION).is_file())
        self.assertTrue(all(r["status"] == "valid" for r in table(self.work / rx.PLAN)))

    def test_package_refuses_a_slot_without_a_valid_run(self):
        plan = self.work / rx.PLAN
        rows = table(plan)
        rows[0]["status"] = "invalid"
        rx.write_table(plan, rx.PLAN_FIELDS, rows)
        with self.assertRaisesRegex(rx.ExperimentError, "1 combinaciones no tienen una ejecución válida"):
            rx.package(self.experiment_, self.work)

    def test_reveal_refuses_an_incomplete_or_invalid_adjudication(self):
        quiet(rx.package, self.experiment_, self.work)
        with self.assertRaisesRegex(rx.ExperimentError, "no hay adjudicación"):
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
