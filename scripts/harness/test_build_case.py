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

    def run_script(self, *extra: str) -> subprocess.CompletedProcess:
        return subprocess.run(
            [sys.executable, "-I", str(SCRIPT), "--repo", str(self.src), "--base", self.base,
             "--head", self.head, "--harness", self.harness, "--out", str(self.out), *extra],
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

    def test_refuses_an_existing_output_folder(self) -> None:
        self.out.mkdir()
        (self.out / "x").write_text("x", encoding="utf-8")
        run = self.run_script()
        self.assertEqual(run.returncode, 2)
        self.assertFalse((self.out / ".git").exists())


if __name__ == "__main__":
    unittest.main()
