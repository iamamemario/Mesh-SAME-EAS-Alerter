"""Stand-in meshtasticd with a channel table. Encodes only the few protobuf fields used."""
import socket
import threading


def varint(n):
    out = b""
    while n > 127:
        out += bytes([n & 127 | 128])
        n >>= 7
    return out + bytes([n])


def field(number, value):
    if isinstance(value, int):
        return varint(number << 3) + varint(value)
    return varint(number << 3 | 2) + varint(len(value)) + value


def fields(data):
    out, at = {}, 0

    def number():
        nonlocal at
        value = shift = 0
        while True:
            b = data[at]
            at += 1
            value |= (b & 127) << shift
            shift += 7
            if b < 128:
                return value

    while at < len(data):
        key = number()
        if key & 7 == 0:
            out[key >> 3] = number()
        else:
            size = {2: None, 5: 4, 1: 8}[key & 7]
            size = number() if size is None else size
            out[key >> 3] = data[at:at + size]
            at += size
    return out


class Meshtastic:
    def __init__(self, managed=False):
        # index: (role, name, key)
        self.channels = {0: (1, "", b"\1"), 1: (2, "Weather", bytes(16)), **{i: (0, "", b"") for i in range(2, 8)}}
        self.managed = managed
        self.sent = []

    def config(self, nonce):
        yield field(3, field(1, 42))
        yield field(4, field(1, 42) + field(2, field(2, b"Roof node")))
        yield field(4, field(1, 43) + field(2, field(2, b"Someone else")))
        for i, (role, name, key) in self.channels.items():
            yield field(10, field(1, i) + field(2, field(2, key) + field(3, name.encode())) + field(3, role))
        yield field(7, nonce)

    def handle(self, message, write):
        for payload in self.config(message[3]) if 3 in message else []:
            write(b"\x94\xc3" + len(payload).to_bytes(2, "big") + payload)
        if 1 in message:
            packet = fields(message[1])
            data = fields(packet[4])
            if data[1] == 6:
                assert int.from_bytes(packet[2], "little") == 42
                channel = fields(fields(data[2])[33])
                settings = fields(channel[2])
                if not self.managed:
                    self.channels[channel[1]] = (channel[3], settings[3].decode(), settings[2])
            else:
                self.sent.append((packet.get(3, 0), data[2].decode()))

    def tcp(self):
        server = socket.create_server(("127.0.0.1", 0))

        def loop():
            while True:
                try:
                    client, _ = server.accept()
                except OSError:
                    return
                with client, client.makefile("rb") as stream:
                    try:
                        while head := stream.read(4):
                            self.handle(fields(stream.read(int.from_bytes(head[2:], "big"))), client.sendall)
                    except OSError:
                        pass

        threading.Thread(target=loop, daemon=True).start()
        self.close = server.close
        return "127.0.0.1:%d" % server.getsockname()[1]
