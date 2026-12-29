"""Stand-in MeshCore companion node. Layouts follow examples/companion_radio/MyMesh.cpp."""
import hashlib
import os
import socket
import threading


class Node:
    def __init__(self, channels=None, slots=8, name="Test node"):
        self.name = name
        self.slots = [("", bytes(16))] * slots
        for i, title in (channels or {0: "Public"}).items():
            self.slots[i] = (title, hashlib.sha256(title.encode()).digest()[:16])
        self.messages = []
        self.commands = []
        self.connections = 0
        self.mute = set()
        self.noise = b"console text > here\n"

    def answer(self, f):
        self.commands.append(f[0])
        if f[0] in self.mute:
            return None
        if f[0] == 1 and len(f) >= 8:
            return bytes([5, 1, 22, 22]) + bytes(54) + self.name.encode()
        if f[0] == 22:
            return bytes([13, 14, 50, len(self.slots)]) + bytes(78)
        if f[0] == 5:
            return bytes([9]) + bytes(4)
        if f[0] == 31:
            if f[1] >= len(self.slots):
                return bytes([1, 2])
            title, key = self.slots[f[1]]
            return bytes([18, f[1]]) + title.encode().ljust(32, b"\0") + key
        if f[0] == 32 and len(f) == 50:
            self.slots[f[1]] = (f[2:34].rstrip(b"\0").decode(), f[34:50])
            return b"\0"
        if f[0] == 3:
            # Like the firmware, accept an empty slot without complaint.
            self.messages.append((f[2], f[7:].decode()))
            return b"\0"
        return bytes([1, 1])

    def serve(self, read, write):
        self.connections += 1
        data = b""
        write(self.noise)
        while chunk := read():
            data += chunk
            while len(data) >= 3:
                assert data[:1] == b"<", data
                size = int.from_bytes(data[1:3], "little")
                if len(data) < 3 + size:
                    break
                reply = self.answer(data[3:3 + size])
                data = data[3 + size:]
                # A received packet report can arrive at any time.
                for f in (bytes([0x88, 1, 2, 3]), reply):
                    if f:
                        write(b">" + len(f).to_bytes(2, "little") + f)

    def tcp(self):
        server = socket.create_server(("127.0.0.1", 0))

        def loop():
            while True:
                try:
                    client, _ = server.accept()
                except OSError:
                    return
                with client:
                    try:
                        self.serve(lambda: client.recv(4096), client.sendall)
                    except OSError:
                        pass

        threading.Thread(target=loop, daemon=True).start()
        self.close = server.close
        return "127.0.0.1:%d" % server.getsockname()[1]

    def usb(self):
        import tty
        master, slave = os.openpty()
        tty.setraw(slave)

        def loop():
            try:
                self.serve(lambda: os.read(master, 4096), lambda b: os.write(master, b))
            except OSError:
                pass

        threading.Thread(target=loop, daemon=True).start()
        self.close = lambda: (os.close(slave), os.close(master))
        return os.ttyname(slave)
