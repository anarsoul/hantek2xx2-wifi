#!/usr/bin/env python3
"""Tries the WebSocket and the plain port of a bridge with a scope.

  tools/test-ws.py hantek-XXXX.local[:5025]

No other program may use the scope. It only reads from the scope. The virtual
scope of hantek2xx2-fw passes too.
"""

import base64
import hashlib
import os
import socket
import struct
import sys
import time

PATIENCE = 10
failed = 0


def check(what, got, wanted):
    global failed
    good = got == wanted
    failed += not good
    print("ok  " if good else "FAIL", what, "" if good else "%r, not %r" % (got, wanted))


class WebSocket:
    def __init__(self, address, origin):
        self.socket = socket.create_connection(address, PATIENCE)
        self.stream = self.socket.makefile("rb")
        key = base64.b64encode(os.urandom(16)).decode()
        lines = ["GET / HTTP/1.1", "Host: %s:%d" % address, "Upgrade: websocket",
                 "Connection: Upgrade", "Sec-WebSocket-Version: 13", "Sec-WebSocket-Key: " + key]
        if origin is not None:
            lines.append("Origin: " + origin)
        request = ("\r\n".join(lines) + "\r\n\r\n").encode()
        # In two parts, the first too short to know it as a request.
        self.socket.sendall(request[:2])
        time.sleep(0.05)
        self.socket.sendall(request[2:])
        self.digest = hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()

    def shake(self):
        """The status, and whether the answer fits the key."""
        status = int(self.stream.readline().split()[1])
        lines = iter(lambda: self.stream.readline().strip(), b"")
        headers = {k.lower(): v for k, v in (line.split(b": ", 1) for line in lines)}
        return status, headers.get(b"sec-websocket-accept") == base64.b64encode(self.digest)

    def close(self):
        self.stream.close()
        self.socket.close()

    def send(self, opcode, data):
        mask = os.urandom(4)
        size = bytes([0x80 | len(data)]) if len(data) < 126 else struct.pack(">BH", 0xfe, len(data))
        self.socket.sendall(bytes([0x80 | opcode]) + size + mask
                            + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def receive(self):
        opcode, size = self.stream.read(2)
        if size == 126:
            size, = struct.unpack(">H", self.stream.read(2))
        elif size == 127:
            size, = struct.unpack(">Q", self.stream.read(8))
        return opcode & 15, self.stream.read(size)

    def line(self):
        data = b""
        while not data.endswith(b"\n"):
            data += self.receive()[1]
        return data

    def block(self):
        """The data of a reply `#<d><length><bytes>`, or None for `NAN`."""
        data = self.receive()[1]
        while True:
            if data[:1] != b"#":
                if data.endswith(b"\n"):
                    return None
            elif len(data) >= 2:
                start = 2 + int(data[1:2])
                if len(data) >= start:
                    end = start + int(data[2:start])
                    if len(data) > end:
                        return data[start:end] if data[end:] == b"\n" else b""
            data += self.receive()[1]


def post(address, wait):
    """What a page gets that sends a command without a WebSocket."""
    reply = b""
    with socket.create_connection(address, PATIENCE) as s:
        time.sleep(wait)
        s.sendall(b"POST / HTTP/1.1\r\nHost: x\r\nOrigin: https://example.org\r\n"
                  b"Content-Type: text/plain\r\nContent-Length: 6\r\n\r\n*IDN?\n")
        try:
            while data := s.recv(4096):
                reply += data
        except ConnectionResetError:
            pass
        except TimeoutError:
            reply += b"not closed"
    return reply


def plain(address, half_close=False):
    with socket.create_connection(address, PATIENCE) as s:
        s.sendall(b"*IDN?\n")
        if half_close:
            s.shutdown(socket.SHUT_WR)
        return s.makefile("rb").readline().split(b",")[0]


def main():
    name, _, port = sys.argv[1].partition(":")
    port = int(port or 5025)
    # Once: looking up a name in `.local` can take long.
    address = socket.getaddrinfo(name, port, socket.AF_INET, socket.SOCK_STREAM)[0][4]

    for origin, wanted in (("http://localhost:5173", 101), ("https://fyfar.github.io", 101),
                           ("http://" + address[0], 101), (None, 101),
                           ("https://example.org", 403), ("null", 403)):
        web = WebSocket(address, origin)
        check("page from %s" % origin, web.shake(), (wanted, wanted == 101))
        web.close()

    check("POST", post(address, 0)[:13], b"HTTP/1.1 426 ")
    check("late POST", post(address, 0.5), b"")

    web = WebSocket(address, "http://localhost")
    check("handshake", web.shake(), (101, True))
    web.send(2, b"*ID")
    web.send(1, b"N?\n")
    check("*IDN? in two messages", web.line().split(b",")[0], b"hantek2xx2-fw")
    web.send(9, b"ping")
    check("ping", web.receive(), (10, b"ping"))
    # Longer than what the bridge reads at once.
    web.send(2, b"*IDN?\n" * 50)
    lines = b""
    while lines.count(b"\n") < 50:
        lines += web.receive()[1]
    check("50 commands in one message", lines.count(b"hantek2xx2-fw,"), 50)

    frames, size, start = 0, 0, time.monotonic()
    while time.monotonic() - start < 10:
        web.send(2, b"WAV:FRAM?\n")
        frame = web.block()
        if frame == b"":
            check("the end of a frame", False, True)
            break
        if frame:
            frames += 1
            size += len(frame)
    print("     %d frames in 10 s, %d KiB" % (frames, size / 1024))
    check("WAV:FRAM?", frames > 0, True)
    # A ping while a reply is sent stays out of it.
    web.send(2, b"DISP:DATA?\n")
    web.send(9, b"x")
    data, pongs = b"", 0
    while len(data) < 11 or len(data) < 12 + int(data[2:11]):
        opcode, part = web.receive()
        if opcode == 10:
            pongs += 1
        else:
            data += part
    check("picture and a ping", (data[11:13], data[-1:], pongs), (b"BM", b"\n", 1))
    web.send(8, struct.pack(">H", 1000))
    check("close", web.receive(), (8, struct.pack(">H", 1000)))
    check("the end", web.stream.read(), b"")
    web.close()

    check("a plain program", plain(address), b"hantek2xx2-fw")
    check("one that closes its side", plain(address, True), b"hantek2xx2-fw")

    with socket.create_connection(address, PATIENCE) as s:
        s.sendall(b"*IDN?\n")
        s.makefile("rb").readline()
        web = WebSocket(address, "http://localhost")
        web.socket.settimeout(1)
        try:
            waited = not web.socket.recv(1, socket.MSG_PEEK)
        except TimeoutError:
            waited = True
        web.socket.settimeout(PATIENCE)
    check("a page waits for a program", (waited, web.shake()), (True, (101, True)))
    web.close()
    sys.exit(failed > 0)


main()
