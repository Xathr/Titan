"""Builds in a running Titan and saves what it sends, for `VerifyEdits.java`.

Usage: python3 capture_building.py <port> <output-dir> [stress]

With `stress`, the builder instead places 320 different blocks in one chunk
section, which is more than a palette can hold, to exercise the raw encoding.

A player places a column of stone, a few different blocks on the ground and
breaks a grass block; then a second player joins and receives the edited
chunk. Saves:

  chunk.bin         the edited chunk (0, 0) as the second player received it
  block_update.bin  the first Block Update the builder received
  ack.bin           the first acknowledgement
  edits.txt         "x y z state" for every block that should be in the chunk
"""
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from capture_chunk import Conn, string, varint  # noqa: E402
from capture_packets import join  # noqa: E402

DATA = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../../crates/titan-server/data/world_blocks.txt")
UPDATE, ACK, CHUNK = 8, 4, 46


def pack_pos(x, y, z):
    packed = ((x & 0x3FFFFFF) << 38) | ((z & 0x3FFFFFF) << 12) | (y & 0xFFF)
    return packed - (1 << 64) if packed >= 1 << 63 else packed  # as a signed long


def placeable_items():
    items = []
    for line in open(DATA):
        parts = line.split()
        if parts and parts[0] == "item":
            items.append((int(parts[1]), int(parts[2])))
    return items


def drain_until_ack(conn, saved):
    """Reads until a block acknowledgement, keeping the first update and ack."""
    while True:
        pid, body = conn.read_packet()
        if pid == UPDATE and "update" not in saved:
            saved["update"] = body
        if pid == ACK:
            saved.setdefault("ack", body)
            return


def main():
    port, out = int(sys.argv[1]), sys.argv[2]
    stress = len(sys.argv) > 3 and sys.argv[3] == "stress"
    os.makedirs(out, exist_ok=True)
    builder = join(port, "Builder")
    items = placeable_items()
    saved, expected = {}, {}

    def pick(slot, item):
        builder.send(0x39, struct.pack(">h", 36 + slot) + varint(1) + varint(item) + varint(0) + varint(0))

    def select(slot):
        builder.send(0x36, struct.pack(">h", slot))

    sequence = [0]

    def place(on, face, at, state):
        sequence[0] += 1
        body = varint(0) + struct.pack(">q", pack_pos(*on)) + varint(face)
        body += struct.pack(">fff", 0.5, 1.0, 0.5) + b"\x00\x00" + varint(sequence[0])
        builder.send(0x42, body)
        drain_until_ack(builder, saved)
        expected[at] = state

    def dig(at):
        sequence[0] += 1
        builder.send(0x29, varint(0) + struct.pack(">q", pack_pos(*at)) + b"\x01" + varint(sequence[0]))
        drain_until_ack(builder, saved)
        expected[at] = 0

    if stress:
        # Stand in the middle of the chunk, then build an 8x8 block of ground
        # five layers high, a different block in every cell.
        builder.send(0x1E, struct.pack(">ddd", 8.0, -60.0, 8.0) + b"\x01")
        select(0)
        n = 0
        for layer in range(5):
            for x in range(4, 12):
                for z in range(4, 12):
                    item, state = items[n]
                    pick(0, item)
                    on = (x, -61 + layer, z)
                    place(on, 1, (x, -60 + layer, z), state)
                    n += 1
        return finish(port, out, builder, saved, expected)

    # Ten different blocks in hotbar slots 0..8, then use them.
    chosen = items[:9]
    for slot, (item, _) in enumerate(chosen):
        pick(slot, item)

    # A column of stone (state 1, item 1) two blocks away, six high.
    select(0)
    stone_item, stone_state = chosen[0]
    below = (2, -61, 2)
    for i in range(6):
        place(below, 1, (2, -60 + i, 2), stone_state)
        below = (2, -60 + i, 2)
    # One of each other block along the ground, placed on the grass.
    for slot in range(1, 9):
        select(slot)
        place((-4 + slot, -61, 4), 1, (-4 + slot, -60, 4), chosen[slot][1])
    # And a hole in the ground.
    dig((5, -61, 3))

    finish(port, out, builder, saved, expected)


def finish(port, out, builder, saved, expected):
    builder.sock.settimeout(0.3)
    viewer = join(port, "Viewer")
    while True:
        pid, body = viewer.read_packet()
        if pid == CHUNK and struct.unpack(">ii", body[:8]) == (0, 0):
            open(os.path.join(out, "chunk.bin"), "wb").write(body)
            break
    open(os.path.join(out, "block_update.bin"), "wb").write(saved["update"])
    open(os.path.join(out, "ack.bin"), "wb").write(saved["ack"])
    with open(os.path.join(out, "edits.txt"), "w") as f:
        for (x, y, z), state in sorted(expected.items()):
            f.write(f"{x} {y} {z} {state}\n")
    print(f"saved the edited chunk and {len(expected)} expected block changes to {out}")


main()
