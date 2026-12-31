import os
import subprocess
import tempfile
import unittest
from pathlib import Path

from sim.player import APP, ROOT

PACKAGE = ROOT / "scripts" / "package-pi.sh"


@unittest.skipUnless(os.name == "posix", "Unix")
class Install(unittest.TestCase):
    def test_bundle_without_speech(self):
        with tempfile.TemporaryDirectory() as tmp:
            release, out = Path(tmp, "release"), Path(tmp, "bundle")
            release.mkdir()
            (release / APP).write_text("#!/bin/sh\n")
            subprocess.run([PACKAGE, release, out, "off"], check=True)
            files = {p.name for p in out.iterdir()}
            self.assertLessEqual({APP, "setup", "same-receiver", "same-alerter.env", "same-alerter.service", "LICENSE", "SOURCE.txt"}, files)
            self.assertIn("Commit: ", (out / "SOURCE.txt").read_text())
            self.assertFalse(files & {"models", "wxwhisper", "models.sha256"})
            sums = (out / "SHA256SUMS").read_text()
            for name in (APP, "setup", "same-receiver"):
                self.assertIn(name, sums)
            # Never write into an existing folder.
            again = subprocess.run([PACKAGE, release, out, "off"], capture_output=True)
            self.assertNotEqual(again.returncode, 0)

    def test_installer_arguments(self):
        for script in ("install.sh", "etc/pi/setup", "scripts/package-pi.sh"):
            subprocess.run(["bash", "-n", ROOT / script], check=True)
        shown = subprocess.run([ROOT / "install.sh", "--help"], capture_output=True, text=True, check=True)
        self.assertIn("--speech", shown.stdout)
        self.assertEqual(subprocess.run([ROOT / "install.sh", "hackrf"], capture_output=True).returncode, 2)


if __name__ == "__main__":
    unittest.main()
