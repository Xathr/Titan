"""Captures one example of each interesting play packet from a running Titan.

Usage: python3 capture_packets.py <port> <output-dir>

Two players join, the second leaves, and the first player's view is saved as
`<packet id>.bin` (the packet body without its ID). `VerifyPackets.java`
then decodes the files with the vanilla codecs.
"""
import os
import socket
import struct
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from capture_chunk import Conn, string, varint  # noqa: E402

WANTED = {50: "login", 71: "player_info_update", 124: "system_chat", 115: "set_time",
          70: "player_info_remove", 16: "commands"}


def join(port, name):
    c = Conn(port)
    c.send(0, varint(777) + string("localhost") + struct.pack(">H", port) + varint(2))
    c.send(0, string(name) + b"\0" * 16)
    c.read_packet()
    c.send(3)
    while True:
        pid, body = c.read_packet()
        if pid == 15:
            break
    c.send(7, body)
    while c.read_packet()[0] != 3:
        pass
    c.send(3)
    return c


def main():
    port, out = int(sys.argv[1]), sys.argv[2]
    os.makedirs(out, exist_ok=True)
    seen = {}
    first = join(port, "Observer")
    second = join(port, "Visitor")
    deadline = time.time() + 5
    left = False
    first.sock.settimeout(1.0)
    while time.time() < deadline and set(seen) != set(WANTED):
        try:
            pid, body = first.read_packet()
        except socket.timeout:
            pid = None
        if pid in WANTED and pid not in seen:
            seen[pid] = body
        if not left and {50, 71, 124}.issubset(seen) and 70 not in seen:
            second.sock.close()          # Visitor leaves: Observer gets a removal
            left = True
    for pid, body in seen.items():
        open(os.path.join(out, f"{pid}.bin"), "wb").write(body)
        print(f"saved {WANTED[pid]} ({pid}) {len(body)} bytes")
    missing = set(WANTED) - set(seen)
    if missing:
        sys.exit(f"missing packets: {sorted(missing)}")


if __name__ == "__main__":
    main()
