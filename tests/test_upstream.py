import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from sim.player import ROOT


@unittest.skipUnless(os.name == "posix", "Unix")
class Upstream(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.env = dict(
            os.environ, UPSTREAM=str(self.root / "up"), GH_LOG=str(self.root / "log"), HOME=tmp.name,
            PATH=f"{self.root}/bin:{os.environ['PATH']}", GIT_CONFIG_NOSYSTEM="1",
            GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@example.org",
            GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@example.org")
        (self.root / "bin").mkdir()
        gh = self.root / "bin" / "gh"
        gh.write_text('#!/bin/sh\necho "$@" >> "$GH_LOG"\n'
                      'if [ "$1 $2" = "pr list" ]; then cat "$GH_LOG.seen" 2>/dev/null; fi\n'
                      'if [ "$1 $2" = "pr create" ]; then cat >> "$GH_LOG"; fi\nexit 0\n')
        gh.chmod(0o755)
        self.git("init", "-q", "-b", "master", "up", cwd=self.root)
        self.commit("up", "a", "one\n")
        self.git("clone", "-q", "--bare", "up", "origin", cwd=self.root)
        self.git("clone", "-q", "origin", "fork", cwd=self.root)
        (self.root / "fork" / "scripts").mkdir()
        shutil.copy(ROOT / "scripts" / "check-upstream.sh", self.root / "fork" / "scripts")
        self.git("add", "scripts", cwd=self.root / "fork")
        self.commit("fork", "ours", "fork\n")
        self.git("push", "-q", "origin", "master", cwd=self.root / "fork")

    def git(self, *args, cwd):
        return subprocess.check_output(["git", *args], cwd=cwd, env=self.env, text=True).strip()

    def commit(self, repo, name, text):
        (self.root / repo / name).write_text(text)
        self.git("add", name, cwd=self.root / repo)
        self.git("commit", "-q", "-m", f"Edit {name}", cwd=self.root / repo)

    def check(self):
        master = self.git("rev-parse", "master", cwd=self.root / "origin")
        self.git("checkout", "-q", "master", cwd=self.root / "fork")
        subprocess.run(["scripts/check-upstream.sh"], cwd=self.root / "fork", env=self.env, check=True,
                       stdout=subprocess.DEVNULL)
        # The fork's own branch is never touched.
        self.assertEqual(self.git("rev-parse", "master", cwd=self.root / "origin"), master)
        log = self.root / "log"
        text = log.read_text() if log.exists() else ""
        log.unlink(missing_ok=True)
        branches = self.git("branch", "--format=%(refname:short)", cwd=self.root / "origin").split()
        return text, [b for b in branches if b != "master"]

    def test_nothing_new(self):
        self.assertEqual(self.check(), ("", []))

    def test_clean_change_is_proposed_once_and_tested(self):
        self.commit("up", "b", "two\n")
        log, branches = self.check()
        self.assertEqual(len(branches), 1)
        self.assertIn(f"workflow run check.yml --ref {branches[0]}", log)
        self.assertIn("Edit b", log)
        files = self.git("ls-tree", "--name-only", branches[0], cwd=self.root / "origin").split()
        self.assertLessEqual({"a", "b", "ours"}, set(files))
        (self.root / "log.seen").write_text("1\n")
        self.assertNotIn("pr create", self.check()[0])

    def test_conflict_is_reported_without_a_test_run(self):
        self.commit("fork", "a", "ours\n")
        self.git("push", "-q", "origin", "master", cwd=self.root / "fork")
        self.commit("up", "a", "theirs\n")
        log, branches = self.check()
        self.assertIn("with conflicts", log)
        self.assertNotIn("workflow run", log)
        tip = self.git("rev-parse", "master", cwd=self.root / "up")
        self.assertEqual(self.git("rev-parse", branches[0], cwd=self.root / "origin"), tip)


if __name__ == "__main__":
    unittest.main()
