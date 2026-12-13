"""Tests of build_case.py: the isolated two-commit repository a harness experiment reviews."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parent / "build_case.py"


def git(repo: Path, *args: str) -> str:
    return subprocess.run(
        ["git", "-C", str(repo), *args], check=True, capture_output=True, text=True
    ).stdout.strip()


def write(repo: Path, rel: str, text: str) -> None:
    path = repo / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def commit(repo: Path, message: str) -> str:
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "-m", message)
    return git(repo, "rev-parse", "HEAD")


def commit_without_message(repo: Path) -> str:
    git(repo, "add", "-A")
    git(repo, "commit", "-q", "--allow-empty-message", "-m", "")
    return git(repo, "rev-parse", "HEAD")


class BuildCaseTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.src = root / "src"
        self.src.mkdir()
        git(self.src, "init", "-q", "-b", "main")
        git(self.src, "config", "user.name", "Test")
        git(self.src, "config", "user.email", "test@example.invalid")
        write(self.src, "src/lib.rs", "fn a() {}\n")
        write(self.src, "AGENTS.md", "old agents\n")
        write(self.src, "docs/reviews/f/2026-01-01-code.md", "answer: R1\n")
        write(self.src, ".engram/config.json", "{}\n")
        self.base = commit(self.src, "feat: base")
        write(self.src, "src/lib.rs", "fn a() {}\nfn b() {}\n")
        write(self.src, "docs/reports/r.md", "answer again\n")
        write(self.src, "odd/done/m/f.md", "archived answer\n")
        write(self.src, "docs/methodology/review-findings.tsv", "catalog\n")
        self.head = commit(self.src, "feat: add b\n\nBody of the change.")
        write(self.src, "AGENTS.md", "current agents\n")
        write(self.src, ".agents/skills/review-code/SKILL.md", "## What to check\n\n- Specs.\n")
        write(self.src, "docs/methodology/review-rules.md", "RR1\n")
        self.harness = commit(self.src, "docs: current harness")
        self.out = root / "case"
        self.patch = root / "candidate.patch"
        self.patch.write_text(
            "--- a/.agents/skills/review-code/SKILL.md\n"
            "+++ b/.agents/skills/review-code/SKILL.md\n"
            "@@ -1,3 +1,4 @@\n"
            " ## What to check\n"
            " \n"
            " - Specs.\n"
            "+- Portability.\n",
            encoding="utf-8",
        )

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def run_script(self, *extra: str, base=None, head=None, out=None) -> subprocess.CompletedProcess:
        return subprocess.run(
            [sys.executable, "-I", str(SCRIPT), "--repo", str(self.src), "--base", base or self.base,
             "--head", head or self.head, "--harness", self.harness, "--out", str(out or self.out), *extra],
            capture_output=True, text=True,
        )

    def test_builds_two_commits_without_the_evidence_and_with_the_current_harness(self) -> None:
        run = self.run_script()
        self.assertEqual(run.returncode, 0, run.stderr)
        report = json.loads(run.stdout)
        self.assertTrue(report["diff_matches"])
        self.assertEqual(git(self.out, "rev-list", "--count", "HEAD"), "2")
        for rev in (report["base"], report["head"]):
            files = git(self.out, "ls-tree", "-r", "--name-only", rev).splitlines()
            self.assertFalse([f for f in files if f.startswith(("docs/reviews/", "docs/reports/", "odd/done/", ".engram/"))])
            self.assertNotIn("docs/methodology/review-findings.tsv", files)
            self.assertEqual(git(self.out, "show", f"{rev}:AGENTS.md"), "current agents")
            self.assertEqual(git(self.out, "show", f"{rev}:docs/methodology/review-rules.md"), "RR1")
        self.assertEqual(git(self.out, "diff", "--name-only", report["base"], report["head"]), "src/lib.rs")
        self.assertIn("feat: add b", git(self.out, "log", "-1", "--format=%B"))
        self.assertIn("Body of the change.", git(self.out, "log", "-1", "--format=%B"))
        # No object of the source repository beyond the two snapshots is reachable.
        self.assertNotIn(self.harness, git(self.out, "rev-list", "--all"))

    def test_drops_every_excluded_path_including_the_experiment_records(self) -> None:
        excluded = json.loads(subprocess.run(
            [sys.executable, "-I", "-c",
             "import json, runpy, sys; print(json.dumps(runpy.run_path(sys.argv[1])['EXCLUDED']))", str(SCRIPT)],
            check=True, capture_output=True, text=True).stdout)
        # The removed Spanish translation stays listed: historical trees from 717cc47a still hold it.
        for record in ("docs/methodology/harness-contrast.md", "docs/methodology/harness-contrast.es.md",
                       "docs/methodology/harness-experiments"):
            self.assertIn(record, excluded)
        # An entry with a suffix is a file; any other entry (".engram" included) is a folder.
        for rel in excluded:
            write(self.src, rel if Path(rel).suffix else f"{rel}/evidence.md", "evidence\n")
        head = commit(self.src, "docs: experiment records")
        run = self.run_script(head=head)
        self.assertEqual(run.returncode, 0, run.stderr)
        files = git(self.out, "ls-tree", "-r", "--name-only", "HEAD").splitlines()
        self.assertEqual([f for f in files for rel in excluded if f == rel or f.startswith(rel + "/")], [])

    def test_applies_the_candidate_to_both_commits(self) -> None:
        run = self.run_script("--candidate", str(self.patch))
        self.assertEqual(run.returncode, 0, run.stderr)
        report = json.loads(run.stdout)
        for rev in (report["base"], report["head"]):
            self.assertIn("- Portability.", git(self.out, "show", f"{rev}:.agents/skills/review-code/SKILL.md"))
        self.assertEqual(git(self.out, "diff", "--name-only", report["base"], report["head"]), "src/lib.rs")

    def test_fails_when_a_forbidden_term_is_readable(self) -> None:
        run = self.run_script("--forbid", "fn b")
        self.assertEqual(run.returncode, 1)
        self.assertIn("src/lib.rs", run.stderr)

    def test_fails_when_a_forbidden_term_is_in_the_head_commit_message(self) -> None:
        run = self.run_script("--forbid", "body of the change")
        self.assertEqual(run.returncode, 1)
        self.assertIn("mensaje del commit de cabeza", run.stderr)

    def range_with_a_file_the_archive_drops(self) -> tuple:
        write(self.src, ".gitattributes", "src/lost.txt export-ignore\n")
        write(self.src, "src/lost.txt", "one\n")
        base = commit(self.src, "chore: lost file")
        write(self.src, "src/lost.txt", "two\n")
        return base, commit(self.src, "chore: change the lost file")

    def test_fails_when_the_rebuilt_diff_differs_from_the_historical_one(self) -> None:
        base, head = self.range_with_a_file_the_archive_drops()
        run = self.run_script(base=base, head=head)
        self.assertEqual(run.returncode, 1)
        self.assertFalse(json.loads(run.stdout)["diff_matches"])
        self.assertIn("difiere del histórico", run.stderr)

    def test_compares_only_the_requested_paths(self) -> None:
        base, head = self.range_with_a_file_the_archive_drops()
        inside = self.run_script("--paths", "src", base=base, head=head)
        self.assertEqual(inside.returncode, 1, inside.stderr)
        self.assertFalse(json.loads(inside.stdout)["diff_matches"])
        # A failed check keeps its output folder, so the second build needs another one.
        outside = self.run_script("--paths", "docs", base=base, head=head, out=self.out.with_name("docs-only"))
        self.assertEqual(outside.returncode, 0, outside.stderr)
        report = json.loads(outside.stdout)
        self.assertTrue(report["diff_matches"])
        self.assertEqual(report["paths"], ["docs"])

    def test_keeps_text_that_is_not_utf8(self) -> None:
        (self.src / "src" / "latin.txt").write_bytes("Patr\xf3n\n".encode("cp1252"))
        base = commit(self.src, "feat: cp1252 text")
        (self.src / "src" / "latin.txt").write_bytes("Patr\xf3n\nCanci\xf3n\n".encode("cp1252"))
        head = commit(self.src, "feat: more cp1252 text")
        run = self.run_script("--forbid", "Canci", base=base, head=head)
        self.assertEqual(run.returncode, 1, run.stderr)
        report = json.loads(run.stdout)
        self.assertTrue(report["diff_matches"])
        self.assertEqual(report["forbidden_hits"], 1)

    def test_an_empty_range_message_does_not_match_a_forbidden_term(self) -> None:
        write(self.src, "src/lib.rs", "fn c() {}\n")
        head = commit_without_message(self.src)
        # The harness commit is the empty-message commit's parent, so the range's message is empty.
        self.assertEqual(git(self.src, "rev-parse", f"{head}^"), self.harness)
        run = self.run_script("--forbid", "head", base=self.harness, head=head)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(json.loads(run.stdout)["forbidden_hits"], 0)
        # The built commit does contain "head", so zero hits proves the check reads the real, empty message.
        self.assertEqual(git(self.out, "log", "-1", "--format=%B"), "head")

    def test_a_bad_revision_is_a_usage_error_and_leaves_nothing(self) -> None:
        run = self.run_script(base="no-such-rev")
        self.assertEqual(run.returncode, 2)
        self.assertIn("no-such-rev", run.stderr)
        self.assertFalse(self.out.exists())

    def test_an_invalid_forbid_term_is_a_usage_error_and_leaves_nothing(self) -> None:
        run = self.run_script("--forbid", "(")
        self.assertEqual(run.returncode, 2)
        self.assertIn("git grep", run.stderr)
        self.assertFalse(self.out.exists())

    def test_a_candidate_that_does_not_apply_is_a_usage_error_and_leaves_nothing(self) -> None:
        self.patch.write_text(self.patch.read_text(encoding="utf-8").replace(" - Specs.", " - Other."),
                              encoding="utf-8")
        run = self.run_script("--candidate", str(self.patch))
        self.assertEqual(run.returncode, 2)
        self.assertIn("git apply", run.stderr)
        self.assertFalse(self.out.exists())

    def test_refuses_an_existing_output_folder(self) -> None:
        self.out.mkdir()
        (self.out / "x").write_text("x", encoding="utf-8")
        run = self.run_script()
        self.assertEqual(run.returncode, 2)
        self.assertFalse((self.out / ".git").exists())


if __name__ == "__main__":
    unittest.main()
