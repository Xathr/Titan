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
          70: "player_info_remove", 16: "commands", 1: "spawn_player", 78: "remove_entities",
          54: "move_entity_pos", 55: "move_entity_pos_rot", 57: "move_entity_rot",
          85: "rotate_head", 35: "entity_position_sync"}


def move(c, pid, *parts):
    """Sends a movement packet: doubles, then floats, then the flags byte."""
    body = b""
    for kind, value in parts:
        body += struct.pack(">d" if kind == "d" else ">f", value)
    c.send(pid, body + b"\x01")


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
    deadline = time.time() + 8
    first.sock.settimeout(0.3)
    stage = 0
    next_stage = time.time() + 0.5
    while time.time() < deadline and set(seen) != set(WANTED):
        try:
            pid, body = first.read_packet()
            if pid in WANTED and pid not in seen:
                seen[pid] = body
        except socket.timeout:
            pass
        if time.time() >= next_stage and stage < 5:
            # The Visitor moves in distinct ways, one per tick or so, so the
            # Observer receives each kind of update packet.
            if stage == 0:    # a quarter block east
                move(second, 30, ("d", 0.75), ("d", -60.0), ("d", 0.5))
            elif stage == 1:  # turn on the spot: yaw 30, pitch -20
                move(second, 32, ("f", 30.0), ("f", -20.0))
            elif stage == 2:  # walk and turn: yaw 100, pitch 15
                move(second, 31, ("d", 1.25), ("d", -60.0), ("d", 0.5), ("f", 100.0), ("f", 15.0))
            elif stage == 3:  # a long jump: needs an absolute position
                move(second, 30, ("d", 120.5), ("d", -60.0), ("d", 0.5))
            elif stage == 4:  # leave
                second.sock.close()
            stage += 1
            next_stage = time.time() + 0.4
    for pid, body in seen.items():
        open(os.path.join(out, f"{pid}.bin"), "wb").write(body)
        print(f"saved {WANTED[pid]} ({pid}) {len(body)} bytes")
    missing = set(WANTED) - set(seen)
    if missing:
        sys.exit(f"missing packets: {sorted(missing)}")


if __name__ == "__main__":
    main()
