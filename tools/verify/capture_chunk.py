"""Joins a running Titan server and saves the first chunk packet body to a file.

Usage: python3 capture_chunk.py <port> <output-file>

This is a minimal protocol client used only to feed `VerifyChunk.java`.
"""
import socket
import struct
import sys


def varint(n):
    n &= 0xFFFFFFFF
    out = b""
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out += bytes([b | 0x80])
        else:
            return out + bytes([b])


def string(text):
    raw = text.encode()
    return varint(len(raw)) + raw


class Conn:
    def __init__(self, port):
        self.sock = socket.create_connection(("127.0.0.1", port))
        self.buf = b""

    def exact(self, n):
        while len(self.buf) < n:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise EOFError
            self.buf += chunk
        out, self.buf = self.buf[:n], self.buf[n:]
        return out

    def read_varint(self):
        value, shift = 0, 0
        while True:
            b = self.exact(1)[0]
            value |= (b & 0x7F) << shift
            shift += 7
            if not b & 0x80:
                return value

    def read_packet(self):
        data = self.exact(self.read_varint())
        value, shift, i = 0, 0, 0
        while True:
            b = data[i]
            i += 1
            value |= (b & 0x7F) << shift
            shift += 7
            if not b & 0x80:
                return value, data[i:]

    def send(self, pid, body=b""):
        data = varint(pid) + body
        self.sock.sendall(varint(len(data)) + data)


def main():
    port, out = int(sys.argv[1]), sys.argv[2]
    c = Conn(port)
    c.send(0, varint(777) + string("localhost") + struct.pack(">H", port) + varint(2))
    c.send(0, string("Capture") + b"\0" * 16)
    c.read_packet()                      # login success
    c.send(3)                            # login acknowledged
    while True:
        pid, body = c.read_packet()
        if pid == 15:                    # known packs request
            break
    c.send(7, body)                      # accept the server's packs
    while c.read_packet()[0] != 3:       # until finish configuration
        pass
    c.send(3)
    while True:
        pid, body = c.read_packet()
        if pid == 46:                    # chunk data and update light
            open(out, "wb").write(body)
            print(f"saved {len(body)} bytes to {out}")
            return


if __name__ == "__main__":
    main()
