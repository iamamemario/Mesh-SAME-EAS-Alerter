import os
import subprocess
import tempfile
import unittest
from pathlib import Path

from sim.player import APP, ROOT

LAUNCHER = ROOT / "etc/systemd/same-receiver"


class Service(unittest.TestCase):
    def test_unconfigured_service_stops_before_radio_access(self):
        result = subprocess.run(
            [LAUNCHER], check=False, env={"PATH": "/usr/bin:/bin"}, capture_output=True
        )
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"FREQUENCY_HZ", result.stderr)

    def test_service_preserves_settings(self):
        with tempfile.TemporaryDirectory() as folder:
            for name, body in [
                ("rtl_fm", "echo audio"),
                (APP, 'cat; printf "%s\\n" "$@"'),
            ]:
                script = Path(folder) / name
                script.write_text("#!/bin/sh\n" + body + "\n")
                script.chmod(0o755)
            result = subprocess.run(
                [LAUNCHER],
                check=True,
                capture_output=True,
                text=True,
                env={
                    "PATH": folder + os.pathsep + "/usr/bin:/bin",
                    "FREQUENCY_HZ": "162550000",
                    "ALERT_CHANNEL": "3",
                    "FAST": "1",
                    "PREFIX": "Bay Area",
                    "LOCATIONS": "006085,006087",
                },
            )
            self.assertEqual(
                result.stdout.splitlines(),
                [
                    "audio",
                    "--meshtasticd",
                    "127.0.0.1:4403",
                    "--alert-channel",
                    "3",
                    "--packet-gap-ms",
                    "2000",
                    "--hops",
                    "3",
                    "--timings",
                    "--locations",
                    "006085,006087",
                    "--prefix",
                    "Bay Area",
                    "--fast",
                ],
            )

    def test_capture_and_speech_controls(self):
        with tempfile.TemporaryDirectory() as folder:
            for name, body in [
                ("rtl_fm", "echo audio"),
                (APP, 'cat; printf "%s\\n" "$@" "$SAME_PRECISION"'),
            ]:
                path = Path(folder) / name
                path.write_text("#!/bin/sh\n" + body + "\n")
                path.chmod(0o755)
            env = dict(
                PATH=folder + ":/bin:/usr/bin",
                FREQUENCY_HZ="162550000",
                ALERT_CHANNEL="1",
                RECORD_ALERTS="1",
                KEEP_RECORDINGS="4",
                SAME_MODEL="medium",
                LIVE_SECONDS="25",
                SAME_MODELS=folder,
            )
            # A model that is not installed must not stop alerts.
            result = subprocess.check_output([LAUNCHER], env=env, text=True, stderr=subprocess.DEVNULL)
            self.assertNotIn("--transcribe", result)
            for model in ("small", "medium"):
                (Path(folder) / model).mkdir()
                (Path(folder) / model / "weights.npz").touch()
            result = subprocess.check_output([LAUNCHER], env=env, text=True)
            self.assertIn("--keep-recordings\n4", result)
            self.assertIn("--transcribe\nwxwhisper\n--live-seconds\n25\nq8", result)
            self.assertIn("--persistent", result)
            env["PREVIEW_SECONDS"] = "auto"
            env["ALERT_APP"] = "all"
            for model, seconds in [("small", 5), ("medium", 8)]:
                env["SAME_MODEL"] = model
                result = subprocess.check_output([LAUNCHER], env=env, text=True)
                self.assertIn("--alert-app\nall", result)
                self.assertIn(f"--preview-seconds\n{seconds}", result)
                self.assertNotIn("--live-seconds", result)
            self.assertNotIn("--forward-transcripts", result)
            env.update(EARLY_TRANSCRIPT="1", FORWARD_TRANSCRIPTS="1", TRANSCRIPT_MODE="concise", LIVE_SECONDS="0")
            result = subprocess.check_output([LAUNCHER], env=env, text=True)
            self.assertIn("--early-transcript", result)
            self.assertIn("--forward-transcripts\n--transcript-mode\nconcise", result)
            env["SAME_MODEL"] = "off"
            result = subprocess.check_output([LAUNCHER], env=env, text=True)
            self.assertIn("--record-dir", result)
            self.assertNotIn("--transcribe", result)

    def test_network_choice(self):
        with tempfile.TemporaryDirectory() as folder:
            for name, body in [("rtl_fm", "echo audio"), (APP, 'cat; printf "%s " "$@"')]:
                path = Path(folder) / name
                path.write_text("#!/bin/sh\n" + body + "\n")
                path.chmod(0o755)
            base = {"PATH": folder + ":/bin:/usr/bin", "FREQUENCY_HZ": "162550000", "PACKET_BYTES": "200"}

            def flags(**env):
                return subprocess.check_output([LAUNCHER], env={**base, **env}, text=True)

            out = flags(NETWORK="meshcore", MESHCORE_PORT="/dev/ttyACM0", MESHCORE_CHANNEL="0,2",
                        MESHCORE_CRITICAL_CHANNEL="5", TRACK_DELIVERY="1")
            self.assertIn("--meshcore-port /dev/ttyACM0 --alert-channel none", out)
            self.assertIn("--network meshcore --meshcore-channel 0,2 --meshcore-critical-channel 5", out)
            self.assertNotIn("--meshtasticd", out)
            self.assertNotIn("--track-delivery", out)
            out = flags(NETWORK="both", ALERT_CHANNEL="1", CRITICAL_CHANNEL="3", MESHTASTIC_LINK="usb",
                        MESHTASTIC_PORT="/dev/ttyUSB0", MESHCORE_LINK="tcp", MESHCORE_ADDRESS="node:5000",
                        MESHCORE_CHANNEL="")
            self.assertIn("--port /dev/ttyUSB0 --meshcore-host node:5000 --alert-channel 1", out)
            self.assertIn("--meshcore-channel none --critical-channel 3", out)
            out = flags(NETWORK="both", ALERT_CHANNEL="1", DELIVERY="0")
            self.assertIn("--simulate --alert-channel 1", out)
            self.assertNotIn("-host", out)
            # The real parser accepts what the launcher builds.
            for env in [dict(NETWORK="both", ALERT_CHANNEL="1", DELIVERY="0"),
                        dict(NETWORK="meshcore", DELIVERY="0", MESHCORE_CRITICAL_CHANNEL="5")]:
                args = flags(**env).split("\n", 1)[1].split()
                subprocess.run([ROOT / "target/debug" / APP, *args], input=b"", check=True, capture_output=True)
