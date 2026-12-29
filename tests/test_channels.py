"""Channel lists and edits through the paired web panel, against stand-in nodes."""
import base64
import hashlib
import json
import os
import shutil
import signal
import socket
import subprocess
import time
import unittest

from meshcore_node import Node
from meshtastic_node import Meshtastic
from test_mesh_options import pcm
from test_pipeline import BIN
import test_web


@unittest.skipUnless(os.name == "posix" and shutil.which("openssl"), "Unix with OpenSSL")
class Channels(unittest.TestCase):
    setUp = test_web.Web.setUp
    req = test_web.Web.req

    def pair(self, node, **values):
        self.addCleanup(lambda: node.close())
        self.req("/pair", 200, {"code": self.code})
        cfg = self.req("/settings", 200)
        cfg["values"].update(values)
        return cfg

    def radio(self, cfg, expected=200, action="list", network="meshcore", **extra):
        # The page sends only the connection of the radio in question.
        keys = {"meshtastic": ["MESHTASTIC_LINK", "DAEMON_ADDRESS", "MESHTASTIC_PORT"]}.get(
            network, ["MESHCORE_LINK", "MESHCORE_ADDRESS", "MESHCORE_PORT"])
        values = {k: cfg["values"][k] for k in keys}
        return self.req("/radio", expected, {"network": network, "action": action, "values": values, **extra})

    def test_meshcore_list_and_add(self):
        node = Node({0: "Public", 2: "Family"}, name="Base 🏠")
        cfg = self.pair(node, MESHCORE_LINK="tcp", MESHCORE_ADDRESS=node.tcp())
        found = self.radio(cfg)
        self.assertEqual(found["node"], "Base 🏠")
        self.assertEqual([(c["index"], c["name"]) for c in found["channels"]], [(0, "Public"), (2, "Family")])
        added = self.radio(cfg, action="add", name="#weather")
        self.assertNotIn("created", added)
        self.assertEqual(node.slots[1], ("#weather", hashlib.sha256(b"#weather").digest()[:16]))
        self.assertIn({"index": 1, "name": "#weather"}, added["channels"])
        # A generated key is returned once and never stored.
        added = self.radio(cfg, action="add", name="Alerts")
        self.assertEqual(node.slots[3], ("Alerts", bytes.fromhex(added["created"]["key"])))
        self.assertNotIn(added["created"]["key"], (self.root / "channels.json").read_text())
        self.assertNotIn("created", self.req("/settings", 200)["radios"]["meshcore"])
        for name, key in [("Alerts", ""), ("", ""), ("Other", "12"), ("Other", node.slots[2][1].hex())]:
            self.radio(cfg, 400, "add", name=name, key=key)
        self.assertEqual(node.messages, [])

    def test_full_node(self):
        node = Node({i: f"C{i}" for i in range(3)}, slots=3)
        cfg = self.pair(node, MESHCORE_LINK="tcp", MESHCORE_ADDRESS=node.tcp())
        self.assertIn("in use", self.radio(cfg, 400, "add", name="More"))

    def test_meshcore_usb(self):
        node = Node()
        cfg = self.pair(node, MESHCORE_LINK="usb", MESHCORE_PORT=node.usb())
        self.assertEqual(len(self.radio(cfg)["channels"]), 1)

    def test_meshtastic_list_and_add(self):
        node = Meshtastic()
        cfg = self.pair(node, DAEMON_ADDRESS=node.tcp())
        found = self.radio(cfg, network="meshtastic")
        self.assertEqual(found, {"node": "Roof node", "channels": [
            {"index": 0, "name": "Primary"}, {"index": 1, "name": "Weather"}]})
        added = self.radio(cfg, action="add", network="meshtastic", name="Critical")
        self.assertEqual(node.channels[2], (2, "Critical", base64.b64decode(added["created"]["key"])))
        self.assertEqual(node.channels[1][1], "Weather")
        self.radio(cfg, 400, "add", "meshtastic", name="Critical")
        self.radio(cfg, 400, "add", "meshtastic", name="Longer than it may be")
        node.managed = True
        self.assertIn("did not keep", self.radio(cfg, 400, "add", "meshtastic", name="Refused"))

    def test_requests_need_pairing_and_a_plain_endpoint(self):
        node = Node()
        address = node.tcp()
        self.req("/radio", 401, {"network": "meshcore", "action": "list", "values": {}})
        cfg = self.pair(node, MESHCORE_LINK="tcp", MESHCORE_ADDRESS=address)
        self.req("/radio", 403, {"network": "meshcore", "values": cfg["values"]}, "https://example.org")
        for values in [{"MESHCORE_ADDRESS": ""}, {"MESHCORE_ADDRESS": "host"},
                       {"MESHCORE_LINK": "usb", "MESHCORE_PORT": "/etc/passwd"},
                       {"MESHCORE_LINK": "usb", "MESHCORE_PORT": "/dev/../etc/passwd"}]:
            self.radio({"values": {**cfg["values"], **values}}, 400)
        self.radio(cfg, 400, "remove")
        self.radio(cfg, 400, network="other")
        self.assertEqual(node.connections, 0)

    def test_saving_networks_and_channels(self):
        cfg = self.pair(Closed(), NETWORK="both", ALERT_CHANNEL="0,2", CRITICAL_CHANNEL="1,3",
                        MESHCORE_CHANNEL="", MESHCORE_CRITICAL_CHANNEL="4,20")
        for key, bad in [("NETWORK", "none"), ("ALERT_CHANNEL", "8"), ("MESHCORE_CHANNEL", "x"),
                         ("MESHCORE_PORT", "ttyACM0"), ("MESHCORE_ROUTES", "85=1")]:
            self.req("/settings", 400, dict(cfg, values={**cfg["values"], key: bad}))
        self.req("/settings", 200, cfg)
        self.assertEqual(self.req("/settings", 200)["values"], cfg["values"])


    def test_profile_saved_before_meshcore_stays_meshtastic(self):
        cfg = self.pair(Closed())
        old = {k: v for k, v in cfg["values"].items()
               if not k.startswith("MESHCORE_") and k not in
               ("NETWORK", "MESHTASTIC_LINK", "MESHTASTIC_PORT", "CRITICAL_CHANNEL")}
        old.update(DELIVERY="1", ALERT_CHANNEL="4", TEST_CHANNEL="2")
        state = self.root / "old"
        state.mkdir()
        (state / "settings.json").write_text(json.dumps(old))
        for f in ("pair", "cert.pem", "key.pem"):
            shutil.copy(self.root / f, state)
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            self.port = sock.getsockname()[1]
        self.host = f"127.0.0.1:{self.port}"
        launcher = self.root / "launch"
        launcher.write_text(f'#!/bin/sh\nenv > "{state}/env"\n')
        launcher.chmod(0o700)
        proc = subprocess.Popen([BIN, "web", "--dir", state, "--listen", self.host, "--launcher", launcher],
                                stderr=subprocess.DEVNULL)
        self.addCleanup(proc.wait, 3)
        self.addCleanup(proc.terminate)
        for _ in range(100):
            if (state / "env").exists() and "NETWORK=" in (state / "env").read_text():
                break
            time.sleep(.02)
        env = (state / "env").read_text().splitlines()
        for line in ("NETWORK=meshtastic", "MESHTASTIC_LINK=tcp", "DELIVERY=1", "ALERT_CHANNEL=4",
                     "TEST_CHANNEL=2", "CRITICAL_CHANNEL="):
            self.assertIn(line, env)


class Closed:
    def close(self):
        pass


@unittest.skipUnless(os.name == "posix" and shutil.which("openssl"), "Unix with OpenSSL")
class Live(Channels):
    """A running receiver holds the only connection, so the panel must ask it."""
    for name in [n for n in dir(Channels) if n.startswith("test_")]:
        locals()[name] = None

    def test_panel_shares_the_receiver_connection(self):
        node = Node({0: "Public", 1: "Critical"})
        address = node.tcp()
        audio = self.root / "alert.pcm"
        launcher = self.root / "launch"
        launcher.write_text(
            f'#!/bin/sh\necho $$ > "{self.root}/group"\n( while :; do if [ -e "{audio}" ]; then cat "{audio}"; rm "{audio}"; '
            f'else head -c 9600 /dev/zero; sleep .1; fi; done ) | exec {BIN} --dashboard 0 '
            f'--network meshcore --meshcore-host {address}\n')
        launcher.chmod(0o700)
        state = self.root / "live"
        state.mkdir()
        shutil.copy(self.root / "pair", state)
        for f in ("cert.pem", "key.pem"):
            shutil.copy(self.root / f, state)
        # A second controller on its own port, with delivery allowed.
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            self.port = sock.getsockname()[1]
        self.host = f"127.0.0.1:{self.port}"
        proc = subprocess.Popen([BIN, "web", "--dir", state, "--listen", self.host, "--launcher", launcher],
                                stderr=subprocess.DEVNULL, start_new_session=True)

        def stop():
            proc.kill()
            proc.wait(3)
            # The controller starts each receiver in a process group of its own.
            group = self.root / "group"
            if group.exists():
                os.killpg(int(group.read_text()), signal.SIGKILL)

        self.addCleanup(stop)
        for _ in range(100):
            try:
                self.req("/settings", 401)
                break
            except ConnectionRefusedError:
                time.sleep(.02)
        cfg = self.pair(node, DELIVERY="1", NETWORK="meshcore", MESHCORE_LINK="tcp", MESHCORE_ADDRESS=address,
                        MESHCORE_CHANNEL="0", MESHCORE_CRITICAL_CHANNEL="1", SAME_MODEL="off", FORECAST_SECONDS="0")
        self.req("/settings", 200, dict(cfg, confirm=True))
        for _ in range(200):
            if node.connections and (state / "receiver.port").exists() and self.req_ready():
                break
            time.sleep(.05)
        cfg = self.req("/settings", 200)
        added = self.radio(cfg, action="add", name="#eas")
        self.assertIn({"index": 2, "name": "#eas"}, added["channels"])
        self.assertEqual(node.connections, 1)
        data = self.req("/api", 200)
        self.assertEqual(data["link"], "Connected")
        self.assertEqual(data["radios"]["meshcore"]["channels"], added["channels"])
        # Pick the new channel for critical alerts, then hear a warning.
        cfg["values"]["MESHCORE_CRITICAL_CHANNEL"] = "1,2"
        self.req("/settings", 200, dict(cfg, confirm=True))
        for _ in range(100):
            data = self.req("/api", 200)
            if data["config"]["networks"][0]["critical"] == [1, 2]:
                break
            time.sleep(.05)
        tmp = self.root / "tmp.pcm"
        tmp.write_bytes(pcm("TOR", "006085"))
        tmp.rename(audio)
        for _ in range(200):
            if len(node.messages) == 2:
                break
            time.sleep(.05)
        self.assertEqual([ch for ch, _ in node.messages], [1, 2])
        self.assertEqual(node.connections, 1)

    def req_ready(self):
        try:
            return self.req("/api", 200)["link"] == "Connected"
        except (AssertionError, json.JSONDecodeError):
            return False


if __name__ == "__main__":
    unittest.main()
