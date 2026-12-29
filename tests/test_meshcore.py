import os
import time
import tempfile
import unittest
from pathlib import Path

from meshcore_node import Node
from test_mesh_options import pcm
from test_pipeline import run
from sim.player import fixture

LONG = "-".join(f"0060{n:02}" for n in range(1, 40, 2))


class MeshCore(unittest.TestCase):
    def node(self, *args, **kwargs):
        node = Node(*args, **kwargs)
        self.addCleanup(lambda: node.close())
        return node

    def test_simulation_covers_the_chosen_networks(self):
        audio = pcm("TOR", "006085")
        for network, meshtastic, meshcore in [("meshtastic", 1, 0), ("meshcore", 0, 1), ("both", 1, 1)]:
            out = run(audio, "--simulate", "--network", network).stdout
            self.assertEqual(out.count(b"[SIM channel="), meshtastic)
            self.assertEqual(out.count(b"[SIM meshcore channel="), meshcore)

    def test_tcp_critical_and_usual_channels(self):
        node = self.node({0: "Public", 1: "#weather", 5: "Critical"})
        args = ["--network", "meshcore", "--meshcore-host", node.tcp(), "--packet-gap-ms", "0",
                "--meshcore-channel", "0,1", "--meshcore-critical-channel", "1,5"]
        run(pcm("TOR", "006085"), *args)
        self.assertEqual([ch for ch, _ in node.messages], [1, 5])
        self.assertIn("Tornado Warning (TOR) — Santa Clara CA", node.messages[0][1])
        node.messages.clear()
        run(pcm("TOA", "006085"), *args)
        self.assertEqual([ch for ch, _ in node.messages], [0, 1])

    @unittest.skipUnless(os.name == "posix", "Pseudo-terminal")
    def test_usb(self):
        node = self.node()
        run(pcm("TOR", "006085"), "--network", "meshcore", "--meshcore-port", node.usb())
        self.assertEqual([ch for ch, _ in node.messages], [0])

    def test_text_leaves_room_for_the_node_name(self):
        node = self.node()
        run(pcm("TOR", LONG), "--network", "meshcore", "--meshcore-host", node.tcp(), "--packet-gap-ms", "0")
        self.assertGreater(len(node.messages), 2)
        self.assertTrue(all(len(text.encode()) <= 127 for _, text in node.messages))

    def test_empty_and_missing_channels_fail_alone(self):
        node = self.node({0: "Public"})
        result = run(pcm("TOR", "006085"), "--network", "meshcore", "--meshcore-host", node.tcp(),
                     "--packet-gap-ms", "0", "--meshcore-channel", "3,20,0", check=False)
        self.assertEqual([ch for ch, _ in node.messages], [0])
        self.assertIn(b"channel 3 is empty", result.stderr)
        self.assertIn(b"no MeshCore channel 20", result.stderr)
        self.assertNotEqual(result.returncode, 0)

    def test_unanswered_send_is_never_repeated(self):
        node = self.node()
        node.mute.add(3)
        result = run(pcm("TOR", "006085"), "--network", "meshcore", "--meshcore-host", node.tcp(),
                     "--timeout-ms", "500", check=False)
        self.assertEqual(node.commands.count(3), 1)
        self.assertIn(b"did not answer", result.stderr)
        self.assertNotEqual(result.returncode, 0)

    def test_dead_radio_does_not_hold_up_the_other(self):
        node = self.node()
        start = time.monotonic()
        result = run(pcm("TOR", "006085"), "--network", "both", "--host", "127.0.0.1:1", "--attempts", "1",
                     "--meshcore-host", node.tcp(), check=False)
        self.assertLess(time.monotonic() - start, 10)
        self.assertEqual(len(node.messages), 1)
        self.assertIn(b"Radio write failed on Meshtastic", result.stderr)
        self.assertNotEqual(result.returncode, 0)

    def test_history_is_separate_per_network(self):
        with tempfile.TemporaryDirectory() as tmp:
            state = Path(tmp, "active")
            now = time.strftime("%j%H%M", time.gmtime())
            audio = pcm("TOR", "006085", now=now)
            run(audio, "--simulate", "--state-file", state)
            out = run(audio, "--simulate", "--state-file", state, "--network", "both").stdout
            self.assertNotIn(b"[SIM channel=", out)
            self.assertIn(b"[SIM meshcore channel=0]", out)
            active = run(b"", "--simulate", "--state-file", state, "--active").stdout.splitlines()
            self.assertEqual([line.split(b"channel")[0] for line in active], [b"", b"meshcore "])

    def test_tests_stay_off_unless_chosen(self):
        self.assertFalse(run(fixture(), "--simulate", "--network", "meshcore").stdout)
        out = run(fixture(), "--simulate", "--network", "both", "--meshcore-test-channel", "4").stdout
        self.assertNotIn(b"[SIM channel=", out)
        self.assertIn(b"[SIM meshcore channel=4]", out)


if __name__ == "__main__":
    unittest.main()
